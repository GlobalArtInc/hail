import http.client
import json
import os
import pathlib
import re
import signal
import sys
import time
import urllib.error
import urllib.request

API = "https://androidpublisher.googleapis.com"
PACKAGE = "dev.globalart.hail"
EDITS = "/androidpublisher/v3/applications/" + PACKAGE + "/edits"
TRACK = "internal"
BUNDLE = pathlib.Path("target/Hail.aab")
EDIT_ID = re.compile(r"[0-9A-Za-z_-]{1,128}")
DETAIL_LIMIT = 4000
DELETE_ATTEMPTS = 3
FIRST_UPLOAD = (
    "Play does not let the service account release " + PACKAGE + " yet, so this run published nothing and kept "
    "only the signed artifact. Upload the first bundle by hand in Play Console and invite the service account "
    "with permission to release to testing tracks. Later pushes to main publish. See apps/android/README.md."
)


class PublishError(Exception):
    pass


class NotReleasable(PublishError):
    pass


class ApiError(PublishError):
    def __init__(self, method, path, status, detail):
        if status is None:
            message = f"{method} {path} failed: {detail}"
        else:
            message = f"{method} {path} failed with HTTP {status}: {detail}"
        super().__init__(message)
        self.status = status
        self.detail = detail

    def draft_app(self):
        return self.status == 400 and "draft app" in self.detail.lower()


def urllib_transport(method, url, body, headers, timeout):
    request = urllib.request.Request(url, body, headers, method=method)
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return response.status, response.read()
    except urllib.error.HTTPError as error:
        return error.code, error.read()


class Play:
    def __init__(self, token, transport=urllib_transport, pause=time.sleep):
        if not token:
            raise PublishError("PLAY_TOKEN is empty")
        self.token = token
        self.transport = transport
        self.pause = pause

    def scrub(self, text):
        return text.replace(self.token, "[token]")

    def call(self, method, path, body=None, timeout=300):
        headers = {"Authorization": "Bearer " + self.token}
        if isinstance(body, bytes):
            headers["Content-Type"] = "application/octet-stream"
        elif body is not None:
            headers["Content-Type"] = "application/json"
            body = json.dumps(body).encode()
        try:
            status, data = self.transport(method, API + path, body, headers, timeout)
        except (OSError, http.client.HTTPException, ValueError) as error:
            raise ApiError(method, path, None, self.scrub(f"{type(error).__name__}: {error}")) from None
        if not 200 <= status < 300:
            detail = self.scrub(data.decode("utf-8", "replace"))[:DETAIL_LIMIT]
            raise ApiError(method, path, status, detail)
        try:
            answer = json.loads(data or b"{}")
        except ValueError as error:
            raise ApiError(method, path, status, "the answer is not JSON: " + self.scrub(str(error))) from None
        if not isinstance(answer, dict):
            raise ApiError(method, path, status, "the answer is not a JSON object")
        return answer


class Shield:
    def __enter__(self):
        self.saved = {}
        for number in (signal.SIGINT, signal.SIGTERM):
            try:
                self.saved[number] = signal.signal(number, signal.SIG_IGN)
            except ValueError:
                pass
        return self

    def __exit__(self, *details):
        for number, handler in self.saved.items():
            signal.signal(number, signal.SIG_DFL if handler is None else handler)


def abandon(play, edit):
    with Shield():
        last = None
        for attempt in range(DELETE_ATTEMPTS):
            if attempt:
                play.pause(attempt)
            try:
                play.call("DELETE", edit, timeout=8)
                print("Deleted the uncommitted edit", edit, file=sys.stderr)
                return
            except ApiError as error:
                if error.status == 404:
                    print("The edit", edit, "is already closed:", error, file=sys.stderr)
                    return
                last = error
        print("Could not delete the edit", edit, "so it stays open in Play:", last, file=sys.stderr)


def highest_code(tracks):
    try:
        codes = [
            int(code)
            for track in tracks.get("tracks", [])
            for release in track.get("releases", [])
            for code in release.get("versionCodes", [])
        ]
    except (AttributeError, TypeError, ValueError):
        raise PublishError("Play listed the tracks in a shape publish.py does not understand") from None
    return max(codes, default=None)


def open_edit(play):
    try:
        created = play.call("POST", EDITS, {})
    except ApiError as error:
        if error.status in (403, 404):
            raise NotReleasable(f"{error}\n{FIRST_UPLOAD}") from None
        raise
    edit = str(created.get("id", ""))
    if not EDIT_ID.fullmatch(edit):
        raise PublishError("Play returned an edit without a usable id")
    return EDITS + "/" + edit


def release(play, code, bundle, status):
    edit = open_edit(play)
    committed = False
    try:
        highest = highest_code(play.call("GET", edit + "/tracks"))
        if highest is not None and int(code) <= highest:
            raise PublishError(f"Version code {code} is not above {highest}, the highest one already on a track")
        uploaded = play.call("POST", "/upload" + edit + "/bundles?uploadType=media", bundle)
        if str(uploaded.get("versionCode")) != code:
            raise PublishError(f"Play read version code {uploaded.get('versionCode')} from the bundle, expected {code}")
        track = {"track": TRACK, "releases": [{"status": status, "versionCodes": [code]}]}
        play.call("PUT", edit + "/tracks/" + TRACK, track)
        play.call("POST", edit + ":validate")
        play.call("POST", edit + ":commit")
        committed = True
    finally:
        if not committed:
            abandon(play, edit)


def publish(play, code, bundle):
    if not re.fullmatch(r"[1-9][0-9]{0,9}", code):
        raise PublishError("VERSION_CODE must be a positive whole number")
    try:
        release(play, code, bundle, "completed")
    except ApiError as error:
        if not error.draft_app():
            raise
        print("Play answered:", error, file=sys.stderr)
        release(play, code, bundle, "draft")
        return (
            f"Play Console still lists {PACKAGE} as a draft app, so version code {code} went to internal testing "
            "as a draft release. Testers get it only after it is rolled out in Play Console under Test and release, "
            "Internal testing. Later runs publish completed releases once the app has left the draft state."
        )
    return f"Published version code {code} to internal testing."


def read_bundle():
    try:
        return BUNDLE.read_bytes()
    except OSError as error:
        raise PublishError(f"Cannot read {BUNDLE}: {error.strerror or error}") from None


def mark(state):
    output = os.environ.get("GITHUB_OUTPUT")
    if output:
        with open(output, "a", encoding="utf-8") as handle:
            handle.write("state=" + state + "\n")


def report(text):
    print(text)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as handle:
            handle.write(text + "\n")


def terminate(number, frame):
    raise SystemExit(128 + number)


def main():
    signal.signal(signal.SIGTERM, terminate)
    try:
        play = Play(os.environ.get("PLAY_TOKEN", ""))
        report(publish(play, os.environ.get("VERSION_CODE", ""), read_bundle()))
    except NotReleasable as error:
        print("::warning title=Google Play::" + FIRST_UPLOAD)
        report(f"Nothing was published: {error}")
        mark("not allowed yet")
        return 0
    except PublishError as error:
        report(f"Publishing failed: {error}")
        return 1
    except (KeyboardInterrupt, SystemExit):
        report("Publishing was interrupted.")
        raise
    return 0


if __name__ == "__main__":
    sys.exit(main())
