"""Spielt GitHub: liefert Dateien aus ORDNER. ORDNER/MODE stört die Antworten.

ok | 404 | 429 | 500 | kurz (bricht in der Hälfte ab) | haengt (schweigt)
MODE gilt für alles, MODE.archiv nur für Archive.
"""
import http.server
import pathlib
import sys
import time

root = pathlib.Path(sys.argv[1])


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        name = pathlib.PurePosixPath(self.path).name
        mode = "ok"
        for f in ("MODE.archiv", "MODE") if name.endswith(".gz") else ("MODE",):
            if (root / f).exists():
                mode = (root / f).read_text().strip()
                break
        if mode == "haengt":
            time.sleep(4)
            return
        path = root / name
        if mode.isdigit() or not path.is_file():
            self.send_response(int(mode) if mode.isdigit() else 404)
            self.end_headers()
            return
        body = path.read_bytes()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body[: len(body) // 2] if mode == "kurz" else body)


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
(root / "PORT.tmp").write_text(str(server.server_port))
(root / "PORT.tmp").rename(root / "PORT")
server.serve_forever()
