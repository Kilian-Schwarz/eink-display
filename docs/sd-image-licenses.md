# Licenses in the SD image

English · [Deutsch](sd-image-licenses.de.md)

The image is Raspberry Pi OS Lite with our program added. Linux, systemd and the other packages are under their own licenses, many of them under the GPL. The PolyForm license applies only to our program and does not restrict your rights in those packages.

`packaging/image/basis.json` records which image it is based on, with date and checksum. We change settings and remove packages; the programs themselves stay unmodified. The license texts are in the image under `/usr/share/doc/<package>/copyright`.

Source code: `apt source <package>` with the package sources of Debian (<https://deb.debian.org/debian>) and Raspberry Pi (<https://archive.raspberrypi.com/debian>), older versions under <https://snapshot.debian.org>. Kernel: <https://github.com/raspberrypi/linux>. If you cannot find the source of a package, open an issue.
