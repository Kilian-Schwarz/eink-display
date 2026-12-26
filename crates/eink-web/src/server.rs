//! Verbindungen mit Zeitlimits: `axum::serve` kennt keine, und ein träger
//! Client soll weder Speicher noch Verbindungsplätze dauerhaft belegen.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::extract::connect_info::Connected;
use axum::serve::{IncomingStream, Listener};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{sleep, sleep_until, Instant, Sleep};

/// Kopf begonnen, aber nichts kommt mehr.
const READ_STALL: Duration = Duration::from_secs(15);
/// Offene Verbindung ohne nächste Anfrage.
const IDLE: Duration = Duration::from_secs(60);
/// Der Client nimmt die Antwort nicht ab.
const WRITE_STALL: Duration = Duration::from_secs(30);
const MAX_CONNECTIONS: usize = 128;

/// Bedient `router`, bis `shutdown` fertig ist.
pub async fn serve(
    listener: TcpListener,
    router: axum::Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> io::Result<()> {
    let listener =
        Timed { inner: listener, slots: Arc::new(Semaphore::new(MAX_CONNECTIONS)) };
    axum::serve(listener, router.into_make_service_with_connect_info::<Peer>())
        .with_graceful_shutdown(shutdown)
        .await
}

/// Zustand einer Verbindung, den auch die Anfragen sehen.
#[derive(Debug)]
pub(crate) struct Conn {
    busy: AtomicUsize,
    released: Mutex<Instant>,
}

impl Conn {
    /// Solange der Wert lebt, wird an einer Anfrage gearbeitet; die Zeitlimits
    /// der Verbindung ruhen. Für den Anfragekörper gelten eigene.
    pub(crate) fn busy(self: &Arc<Self>) -> Busy {
        self.busy.fetch_add(1, Ordering::SeqCst);
        Busy(self.clone())
    }
}

pub(crate) struct Busy(Arc<Conn>);

impl Drop for Busy {
    fn drop(&mut self) {
        *self.0.released.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Peer {
    pub remote: SocketAddr,
    pub local: SocketAddr,
    pub conn: Arc<Conn>,
}

impl Connected<IncomingStream<'_, Timed>> for Peer {
    fn connect_info(stream: IncomingStream<'_, Timed>) -> Self {
        stream.remote_addr().clone()
    }
}

pub(crate) struct Timed {
    inner: TcpListener,
    slots: Arc<Semaphore>,
}

impl Listener for Timed {
    type Io = Stream;
    type Addr = Peer;

    async fn accept(&mut self) -> (Stream, Peer) {
        loop {
            let Ok(slot) = self.slots.clone().acquire_owned().await else {
                // Der Zähler wird nie geschlossen.
                sleep(Duration::from_secs(1)).await;
                continue;
            };
            let accepted = self.inner.accept().await.and_then(|(s, remote)| {
                let local = s.local_addr()?;
                Ok((s, remote, local))
            });
            match accepted {
                Ok((inner, remote, local)) => {
                    let now = Instant::now();
                    let conn = Arc::new(Conn {
                        busy: AtomicUsize::new(0),
                        released: Mutex::new(now),
                    });
                    let stream = Stream {
                        inner,
                        conn: conn.clone(),
                        last: now,
                        answered: false,
                        receiving: false,
                        read_timer: Box::pin(sleep(READ_STALL)),
                        write_timer: None,
                        _slot: slot,
                    };
                    return (stream, Peer { remote, local, conn });
                }
                Err(e) => {
                    log::warn!("Verbindung nicht angenommen: {e}");
                    sleep(Duration::from_millis(200)).await;
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<Peer> {
        let local = self.inner.local_addr()?;
        let conn =
            Arc::new(Conn { busy: AtomicUsize::new(0), released: Mutex::new(Instant::now()) });
        Ok(Peer { remote: local, local, conn })
    }
}

pub(crate) struct Stream {
    inner: TcpStream,
    conn: Arc<Conn>,
    /// Letzter Fortschritt in eine der beiden Richtungen.
    last: Instant,
    /// Es ging schon eine Antwort hinaus.
    answered: bool,
    /// Seit der letzten Antwort kamen Bytes.
    receiving: bool,
    read_timer: Pin<Box<Sleep>>,
    write_timer: Option<Pin<Box<Sleep>>>,
    _slot: OwnedSemaphorePermit,
}

impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        let before = buf.filled().len();
        match Pin::new(&mut this.inner).poll_read(cx, buf) {
            Poll::Ready(result) => {
                if buf.filled().len() > before {
                    this.last = Instant::now();
                    this.receiving = true;
                }
                return Poll::Ready(result);
            }
            Poll::Pending => {}
        }
        let limit = if this.receiving || !this.answered { READ_STALL } else { IDLE };
        let released = *this.conn.released.lock().unwrap_or_else(PoisonError::into_inner);
        let due = this.last.max(released) + limit;
        // Der Wecker steht nie später als `due`, sonst bliebe ein Limit liegen.
        if this.read_timer.deadline() > due {
            this.read_timer.as_mut().reset(due);
        }
        while this.read_timer.as_mut().poll(cx).is_ready() {
            let now = Instant::now();
            if this.conn.busy.load(Ordering::SeqCst) > 0 {
                this.read_timer.as_mut().reset(now + limit);
            } else if now >= due {
                return Poll::Ready(Err(io::ErrorKind::TimedOut.into()));
            } else {
                this.read_timer.as_mut().reset(due);
            }
        }
        Poll::Pending
    }
}

impl Stream {
    /// Bricht ab, wenn das Schreiben zu lange stockt.
    fn progress<T>(
        &mut self,
        cx: &mut Context<'_>,
        result: Poll<io::Result<T>>,
    ) -> Poll<io::Result<T>> {
        match result {
            Poll::Ready(r) => {
                self.write_timer = None;
                Poll::Ready(r)
            }
            Poll::Pending => {
                let timer = self
                    .write_timer
                    .get_or_insert_with(|| Box::pin(sleep_until(Instant::now() + WRITE_STALL)));
                match timer.as_mut().poll(cx) {
                    Poll::Ready(()) => Poll::Ready(Err(io::ErrorKind::TimedOut.into())),
                    Poll::Pending => Poll::Pending,
                }
            }
        }
    }

    fn wrote(&mut self) {
        self.last = Instant::now();
        self.answered = true;
        self.receiving = false;
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.inner).poll_write(cx, buf);
        if result.is_ready() {
            self.wrote();
        }
        self.progress(cx, result)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.inner).poll_write_vectored(cx, bufs);
        if result.is_ready() {
            self.wrote();
        }
        self.progress(cx, result)
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let result = Pin::new(&mut self.inner).poll_flush(cx);
        self.progress(cx, result)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let result = Pin::new(&mut self.inner).poll_shutdown(cx);
        self.progress(cx, result)
    }
}
