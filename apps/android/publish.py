import json
import os
import pathlib
import urllib.request

API = "https://androidpublisher.googleapis.com"
APP = "/androidpublisher/v3/applications/dev.globalart.hail/edits"


def request(method, path, body=None):
    headers = {"Authorization": "Bearer " + os.environ["PLAY_TOKEN"]}
    if isinstance(body, bytes):
        headers["Content-Type"] = "application/octet-stream"
    elif body is not None:
        headers["Content-Type"] = "application/json"
        body = json.dumps(body).encode()
    req = urllib.request.Request(API + path, body, headers, method=method)
    with urllib.request.urlopen(req, timeout=300) as response:
        return json.loads(response.read() or b"{}")


def publish():
    code = os.environ["VERSION_CODE"]
    bundle = pathlib.Path("target/Hail.aab").read_bytes()
    edit = APP + "/" + request("POST", APP, {})["id"]
    try:
        uploaded = request("POST", "/upload" + edit + "/bundles?uploadType=media", bundle)
        if str(uploaded["versionCode"]) != code:
            raise ValueError("Unexpected version code")
        release = {"status": "completed", "versionCodes": [code]}
        request("PUT", edit + "/tracks/internal", {"track": "internal", "releases": [release]})
        request("POST", edit + ":validate")
        request("POST", edit + ":commit")
    except Exception:
        try:
            request("DELETE", edit)
        except Exception:
            pass
        raise
    print("Published to internal testing", code)


if __name__ == "__main__":
    publish()
