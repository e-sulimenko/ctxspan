#!/usr/bin/env python3
"""Tiny release mirror for scripts/tests/install_test.sh.

Serves a directory over HTTP on 127.0.0.1 with a random port, and answers
GET/HEAD /releases/latest with a 302 to /releases/tag/v0.0.0, mirroring how
GitHub redirects the `releases/latest` URL. No external network is used.

Usage: fake_release_server.py <docroot> [tag]
Prints the port on stdout, then serves until killed.
"""

import functools
import http.server
import os
import sys

TAG = "v0.0.0"


class Handler(http.server.SimpleHTTPRequestHandler):
    def _latest_redirect(self):
        if self.path.rstrip("/") != "/releases/latest":
            return False
        self.send_response(302)
        self.send_header("Location", "/releases/tag/" + TAG)
        self.send_header("Content-Length", "0")
        self.end_headers()
        return True

    def _tag_page(self):
        # GitHub serves an HTML page at /releases/tag/<tag>; the installer only
        # reads the effective URL, but `curl -f` needs a 2xx status.
        if not self.path.startswith("/releases/tag/"):
            return False
        body = b"<html><title>release</title></html>\n"
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)
        return True

    def do_GET(self):
        if not self._latest_redirect() and not self._tag_page():
            super().do_GET()

    def do_HEAD(self):
        if not self._latest_redirect() and not self._tag_page():
            super().do_HEAD()

    def log_message(self, *args):
        pass


def main():
    global TAG
    if len(sys.argv) not in (2, 3) or not os.path.isdir(sys.argv[1]):
        sys.stderr.write("usage: fake_release_server.py <docroot> [tag]\n")
        return 2
    if len(sys.argv) == 3:
        TAG = sys.argv[2]
    handler = functools.partial(Handler, directory=sys.argv[1])
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    print(server.server_address[1], flush=True)
    server.serve_forever()
    return 0


if __name__ == "__main__":
    sys.exit(main())
