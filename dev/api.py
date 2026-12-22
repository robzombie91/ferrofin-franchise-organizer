"""Small client for the throwaway test server. State (token, API key, ids) lives in RUN_DIR/state.json, never in the repo."""
import json
import os
import time
import uuid
import urllib.error
import urllib.parse
import urllib.request

RUN_DIR = os.environ.get("RUN_DIR", os.path.expanduser("~/run"))
BASE = os.environ.get("BASE", "http://127.0.0.1:18096")
PLUGIN = "d89ae449-6231-413b-b41c-3b68a8d851ca"
STATE = os.path.join(RUN_DIR, "state.json")
DEVICE = uuid.uuid4().hex  # signing in again with the same device revokes the earlier token
_open = urllib.request.build_opener(urllib.request.ProxyHandler({})).open


def auth(token=None):
    value = f'MediaBrowser Client="poc", Device="poc", DeviceId="{DEVICE}", Version="1"'
    return value + (f', Token="{token}"' if token else "")


def call(method, path, token=None, body=None, query=None, raw=False):
    """Returns (status, parsed JSON or bytes)."""
    url = BASE + path + ("?" + urllib.parse.urlencode(query, doseq=True) if query else "")
    data = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Authorization", auth(token))
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with _open(req, timeout=120) as r:
            status, payload = r.status, r.read()
    except urllib.error.HTTPError as e:
        status, payload = e.code, e.read()
    if raw:
        return status, payload
    try:
        return status, json.loads(payload) if payload else None
    except ValueError:
        return status, payload


def login(name, password):
    status, r = call("POST", "/Users/AuthenticateByName", body={"Username": name, "Pw": password})
    assert status == 200, (status, r)
    return r["AccessToken"], r["User"]["Id"]


def state():
    with open(STATE, encoding="utf-8") as f:
        return json.load(f)


def save(values):
    fd = os.open(STATE, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        json.dump(values, f, indent=1)


def wait_scan(token):
    while True:
        _, tasks = call("GET", "/ScheduledTasks", token)
        scan = next(t for t in tasks if t["Key"] == "RefreshLibrary")
        if scan["State"] == "Idle":
            return
        time.sleep(1)


def plugin(method, path, token=None, **kw):
    return call(method, f"/Plugins/{PLUGIN}/web{path}", token, **kw)
