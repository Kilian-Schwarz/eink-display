"""Spielt die GitHub-API, soweit hochladen.sh sie braucht. Ordner als Argument."""
import http.server
import json
import pathlib
import re
import sys
import urllib.parse

root = pathlib.Path(sys.argv[1])
releases, assets = {}, {}


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def answer(self, code, body=b""):
        if not isinstance(body, bytes):
            body = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def handle_one(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        url = urllib.parse.urlparse(self.path)
        if m := re.fullmatch(r"/.+/releases/download/([^/]+)/([^/]+)", url.path):
            tag = releases.get(m[1])
            found = [a["body"] for a in assets.values() if a["release"] == tag and a["name"] == m[2]]
            return self.answer(200, found[0]) if tag and found else self.answer(404)
        if self.headers.get("Authorization") != "Bearer testtoken":
            return self.answer(401, {"message": "Bad credentials"})
        if m := re.search(r"/releases/tags/([^/]+)$", url.path):
            return self.answer(200, {"id": releases[m[1]]}) if m[1] in releases else self.answer(404, {})
        if m := re.search(r"/releases/(\d+)/assets$", url.path):
            n = int(m[1])
            if self.command == "GET":
                return self.answer(200, [{"id": i, "name": a["name"]} for i, a in assets.items() if a["release"] == n])
            name = urllib.parse.parse_qs(url.query)["name"][0]
            if any(a["release"] == n and a["name"] == name for a in assets.values()):
                return self.answer(422, {"message": "already_exists"})
            key = 100 + len(assets) + n * 1000
            while key in assets:
                key += 1
            assets[key] = {"release": n, "name": name, "body": body}
            return self.answer(201, {"id": key})
        if m := re.search(r"/releases/assets/(\d+)$", url.path):
            del assets[int(m[1])]
            return self.answer(204)
        if url.path.endswith("/releases") and self.command == "POST":
            info = json.loads(body)
            assert info["prerelease"] is True
            releases[info["tag_name"]] = len(releases) + 1
            return self.answer(201, {"id": releases[info["tag_name"]]})
        self.answer(404, {})

    do_GET = do_POST = do_DELETE = handle_one


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
(root / "PORT.tmp").write_text(str(server.server_port))
(root / "PORT.tmp").rename(root / "PORT")
server.serve_forever()
