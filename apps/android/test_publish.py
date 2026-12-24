import contextlib
import http.client
import io
import json
import os
import pathlib
import signal
import tempfile
import unittest
from unittest import mock

import publish

TOKEN = "ya29.secret-token"
DRAFT_APP = {"error": {"code": 400, "message": "Only releases with status draft may be created on draft app."}}


class FakePlay:
    def __init__(self, **answers):
        self.answers = answers
        self.calls = []
        self.edits = 0

    def __call__(self, method, url, body, headers, timeout):
        assert url.startswith(publish.API)
        assert headers["Authorization"] == "Bearer " + TOKEN
        path = url[len(publish.API):]
        kind = self.kind(method, path)
        self.calls.append((kind, path, body))
        queue = self.answers.get(kind)
        answer = queue.pop(0) if queue else self.default(kind)
        if isinstance(answer, BaseException):
            raise answer
        status, data = answer
        return status, data if isinstance(data, bytes) else json.dumps(data).encode()

    def kind(self, method, path):
        if method == "POST" and path == publish.EDITS:
            return "insert"
        if method == "DELETE":
            return "delete"
        if method == "GET":
            return "tracks"
        if method == "PUT":
            return "track"
        if "/bundles" in path:
            return "upload"
        return path.rsplit(":", 1)[1]

    def default(self, kind):
        if kind == "insert":
            self.edits += 1
            return 200, {"id": f"e{self.edits}"}
        if kind == "upload":
            return 200, {"versionCode": 1201}
        return 200, b""

    def kinds(self):
        return [kind for kind, _, _ in self.calls]

    def statuses(self):
        return [json.loads(body)["releases"][0]["status"] for kind, _, body in self.calls if kind == "track"]


def run_main(fake, bundle=b"aab"):
    real = publish.Play
    saved = signal.getsignal(signal.SIGTERM)
    stdout = io.StringIO()
    with tempfile.TemporaryDirectory() as scratch:
        path = pathlib.Path(scratch, "Hail.aab")
        if bundle is not None:
            path.write_bytes(bundle)
        summary = pathlib.Path(scratch, "summary")
        output = pathlib.Path(scratch, "output")
        environment = {
            "PLAY_TOKEN": TOKEN,
            "VERSION_CODE": "1201",
            "GITHUB_STEP_SUMMARY": str(summary),
            "GITHUB_OUTPUT": str(output),
        }
        try:
            with mock.patch.dict(os.environ, environment), \
                    mock.patch.object(publish, "BUNDLE", path), \
                    mock.patch.object(publish, "Play", lambda token: real(token, fake, pause=lambda seconds: None)), \
                    contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(io.StringIO()):
                code = publish.main()
        finally:
            signal.signal(signal.SIGTERM, saved)
        read = lambda file: file.read_text() if file.exists() else ""
        return code, stdout.getvalue(), read(summary), read(output)


def run(fake):
    stderr = io.StringIO()
    with contextlib.redirect_stderr(stderr):
        try:
            return publish.publish(publish.Play(TOKEN, fake, pause=lambda seconds: None), "1201", b"aab"), stderr
        except BaseException as error:
            error.stderr = stderr.getvalue()
            raise


class PublishTest(unittest.TestCase):
    def test_publishes_a_completed_release(self):
        fake = FakePlay()
        text, _ = run(fake)
        self.assertEqual(fake.kinds(), ["insert", "tracks", "upload", "track", "validate", "commit"])
        self.assertEqual(fake.statuses(), ["completed"])
        self.assertIn("1201", text)

    def test_draft_app_gets_a_draft_release(self):
        fake = FakePlay(track=[(400, DRAFT_APP)])
        text, _ = run(fake)
        self.assertEqual(fake.statuses(), ["completed", "draft"])
        self.assertIn(("delete", publish.EDITS + "/e1", None), fake.calls)
        self.assertEqual(fake.calls[-1][:2], ("commit", publish.EDITS + "/e2:commit"))
        self.assertIn("draft app", text)

    def test_error_shows_the_body_without_the_token(self):
        body = {"error": {"code": 403, "message": "The caller does not have permission " + TOKEN}}
        fake = FakePlay(upload=[(403, body)])
        with self.assertRaises(publish.ApiError) as caught:
            run(fake)
        self.assertIn("The caller does not have permission", str(caught.exception))
        self.assertNotIn(TOKEN, str(caught.exception))
        self.assertEqual(fake.kinds()[-1], "delete")

    def test_interruption_deletes_the_edit(self):
        fake = FakePlay(upload=[KeyboardInterrupt()])
        with self.assertRaises(KeyboardInterrupt):
            run(fake)
        self.assertEqual(fake.kinds(), ["insert", "tracks", "upload", "delete"])

    def test_refuses_a_code_that_is_not_higher(self):
        tracks = {"tracks": [{"track": "internal", "releases": [{"versionCodes": ["1201"]}]}]}
        fake = FakePlay(tracks=[(200, tracks)])
        with self.assertRaisesRegex(publish.PublishError, "not above 1201"):
            run(fake)
        self.assertEqual(fake.kinds(), ["insert", "tracks", "delete"])

    def test_failed_delete_is_reported(self):
        fake = FakePlay(commit=[(500, b"backend error")], delete=[(503, b"unavailable")] * 3)
        with self.assertRaisesRegex(publish.ApiError, "backend error") as caught:
            run(fake)
        self.assertEqual(fake.kinds().count("delete"), 3)
        self.assertIn("Could not delete the edit " + publish.EDITS + "/e1", caught.exception.stderr)

    def test_missing_app_explains_the_first_upload(self):
        fake = FakePlay(insert=[(404, {"error": {"message": "Package not found: dev.globalart.hail."}})])
        with self.assertRaisesRegex(publish.NotReleasable, "Upload the first bundle by hand"):
            run(fake)
        self.assertEqual(fake.kinds(), ["insert"])

    def test_no_access_yet_warns_and_stays_green(self):
        fake = FakePlay(insert=[(403, {"error": {"message": "The caller does not have permission"}})])
        code, stdout, summary, output = run_main(fake)
        self.assertEqual(code, 0)
        self.assertIn("::warning title=Google Play::" + publish.FIRST_UPLOAD, stdout)
        self.assertIn("Nothing was published", summary)
        self.assertIn(publish.FIRST_UPLOAD, summary)
        self.assertEqual(output, "state=not allowed yet\n")
        self.assertEqual(fake.kinds(), ["insert"])

    def test_other_insert_errors_stay_red(self):
        fake = FakePlay(insert=[(401, b"unauthenticated")])
        code, stdout, summary, output = run_main(fake)
        self.assertEqual(code, 1)
        self.assertNotIn("::warning", stdout)
        self.assertIn("Publishing failed", summary)
        self.assertEqual(output, "")

    def test_missing_bundle_is_reported(self):
        code, _, summary, _ = run_main(FakePlay(), bundle=None)
        self.assertEqual(code, 1)
        self.assertIn("Cannot read", summary)

    def test_broken_answers_become_api_errors(self):
        fake = FakePlay(commit=[(200, b"not json")], delete=[http.client.IncompleteRead(b""), (204, b"")])
        with self.assertRaisesRegex(publish.ApiError, "not JSON"):
            run(fake)
        self.assertEqual(fake.kinds()[-2:], ["delete", "delete"])


if __name__ == "__main__":
    unittest.main()
