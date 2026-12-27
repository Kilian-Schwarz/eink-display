# Lizenzen im SD-Image

[English](sd-image-licenses.md) · Deutsch

Das Image ist Raspberry Pi OS Lite mit unserem Programm daneben. Linux, systemd und die übrigen Pakete stehen unter ihren eigenen Lizenzen, viele unter der GPL. Die PolyForm-Lizenz gilt nur für unser Programm und schränkt deine Rechte an diesen Paketen nicht ein.

Welches Image zugrunde liegt, steht mit Datum und Prüfsumme in `packaging/image/basis.json`. Wir ändern daran Einstellungen und entfernen Pakete, die Programme selbst bleiben unverändert. Lizenztexte liegen im Image unter `/usr/share/doc/<paket>/copyright`.

Quelltexte: `apt source <paket>` mit den Paketquellen von Debian (<https://deb.debian.org/debian>) und Raspberry Pi (<https://archive.raspberrypi.com/debian>), ältere Stände unter <https://snapshot.debian.org>. Kernel: <https://github.com/raspberrypi/linux>. Findest du die Quelle zu einem Paket nicht, öffne ein Issue.
