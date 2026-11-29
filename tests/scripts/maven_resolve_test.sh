#!/usr/bin/env bash
# Hermetic self-tests for scripts/maven_resolve.py retry & caching behavior.
# No network access; stubs urllib.request.urlopen and time.sleep in-process.
#
#   bash tests/scripts/maven_resolve_test.sh
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"

python3 - "$ROOT/scripts" <<'PY'
import io
import sys
import urllib.error
import urllib.request

sys.path.insert(0, sys.argv[1])
import maven_resolve as mr

mr.REPOS = ["https://repo-a/", "https://repo-b/"]
mr.MAX_RETRIES = 3
mr.RETRY_BASE_DELAY = 0.01

sleeps = []
mr.time.sleep = lambda d: sleeps.append(d)

class FakeResp:
    def __init__(self, payload: bytes):
        self._payload = payload
    def read(self) -> bytes:
        return self._payload
    def __enter__(self):
        return self
    def __exit__(self, *args):
        return False

# 1. Transient 503 succeeds on retry and caches the result.
mr.CACHE.clear()
calls = []
def req_url(req):
    if isinstance(req, urllib.request.Request):
        assert req.get_header("User-agent") == mr.USER_AGENT
        return req.full_url
    return req

def fake_retry(req, timeout=120):
    url = req_url(req)
    calls.append(url)
    if url.startswith("https://repo-a/"):
        raise urllib.error.HTTPError(url, 404, "Not Found", {}, io.BytesIO())
    if len(calls) < 3:
        raise urllib.error.HTTPError(url, 503, "Unavailable", {}, io.BytesIO())
    return FakeResp(b"pom-bytes")

urllib.request.urlopen = fake_retry
got = mr.fetch("org/example/foo/1.0/foo-1.0.pom")
assert got == ("https://repo-b/", b"pom-bytes"), f"unexpected fetch result: {got}"
assert len(sleeps) == 1, f"expected 1 retry backoff sleep, got {sleeps}"
assert "org/example/foo/1.0/foo-1.0.pom" in mr.CACHE

# 2. Persistent transient failure (503) is NOT permanently negative-cached.
mr.CACHE.clear()
sleeps.clear()
def fake_always_503(req, timeout=120):
    url = req_url(req)
    raise urllib.error.HTTPError(url, 503, "Unavailable", {}, io.BytesIO())

urllib.request.urlopen = fake_always_503
assert mr.fetch("org/example/bar/1.0/bar-1.0.pom") is None
assert "org/example/bar/1.0/bar-1.0.pom" not in mr.CACHE, "transient failure must not be cached"

# 3. Definitive 404 across all repos IS negative-cached without retry sleeps.
mr.CACHE.clear()
sleeps.clear()
def fake_404(req, timeout=120):
    url = req_url(req)
    raise urllib.error.HTTPError(url, 404, "Not Found", {}, io.BytesIO())

urllib.request.urlopen = fake_404
assert mr.fetch("org/example/missing/1.0/missing-1.0.pom") is None
assert sleeps == [], f"404 should not sleep/retry, got {sleeps}"
assert mr.CACHE.get("org/example/missing/1.0/missing-1.0.pom") is None
assert "org/example/missing/1.0/missing-1.0.pom" in mr.CACHE

print("ok   - maven_resolve retry and negative-cache semantics")
PY
