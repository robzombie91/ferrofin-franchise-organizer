#!/usr/bin/env python3
"""Points the installed plugin at the test server with the test API key. Install first: copy dist/*.wasm to RUN_DIR/data/plugins and restart."""
import json

import api

token, _ = api.login("admin", "synthetic-admin")
config = {"ServerUrl": api.BASE, "ApiKey": api.state()["apiKey"]}
print(api.call("POST", f"/Plugins/{api.PLUGIN}/Configuration", token, config))
health = api.plugin("GET", "/Health", token)
print(health[0], json.dumps(health[1], indent=1))
