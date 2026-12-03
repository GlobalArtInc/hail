use std::fs::File;
use std::io::Read as _;
use std::net::SocketAddr;
use std::os::fd::AsRawFd as _;

use super::support::{bench, connect};
use crate::tests::peer::Peer;
use crate::tests::{Scratch, block_on, exclusive};

struct StderrCapture {
    saved: libc::c_int,
    file: File,
}

impl StderrCapture {
    fn start(scratch: &Scratch) -> StderrCapture {
        let path = scratch.0.join("stderr.log");
        let file = File::options()
            .create_new(true)
            .read(true)
            .write(true)
            .open(path)
            .expect("capture file");
        let saved = unsafe { libc::dup(libc::STDERR_FILENO) };
        assert!(saved >= 0, "stderr cannot be duplicated");
        let redirected = unsafe { libc::dup2(file.as_raw_fd(), libc::STDERR_FILENO) };
        assert_eq!(
            redirected,
            libc::STDERR_FILENO,
            "stderr cannot be redirected"
        );
        StderrCapture { saved, file }
    }

    fn finish(mut self) -> Vec<u8> {
        self.restore();
        let mut captured = Vec::new();
        let mut file = self.file.try_clone().expect("capture file handle");
        std::io::Seek::rewind(&mut file).expect("rewind capture");
        file.read_to_end(&mut captured).expect("read capture");
        captured
    }

    fn restore(&mut self) {
        if self.saved >= 0 {
            let restored = unsafe { libc::dup2(self.saved, libc::STDERR_FILENO) };
            unsafe { libc::close(self.saved) };
            self.saved = -1;
            assert_eq!(restored, libc::STDERR_FILENO, "stderr cannot be restored");
        }
    }
}

impl Drop for StderrCapture {
    fn drop(&mut self) {
        self.restore();
    }
}

fn request(peer: &Peer, engine: SocketAddr, method: &[u8], uri: &[u8], branch: &str) -> Vec<u8> {
    let local = peer.address();
    let mut text = Vec::new();
    text.extend_from_slice(method);
    text.push(b' ');
    text.extend_from_slice(uri);
    text.extend_from_slice(
        format!(" SIP/2.0\r\nVia: SIP/2.0/UDP {local};branch=z9hG4bK{branch};rport\r\nMax-Forwards: 70\r\nFrom: <sip:2002@{local}>;tag=junk{branch}\r\nTo: <sip:1001@{engine}>\r\nCall-ID: junk-{branch}@peer\r\nCSeq: 1 ")
            .as_bytes(),
    );
    text.extend_from_slice(method);
    text.extend_from_slice(b"\r\nContent-Length: 0\r\n\r\n");
    text
}

#[test]
fn unhandled_requests_and_responses_are_answered_without_echoing_them_to_stderr() {
    let _guard = exclusive();
    let mut bench = bench(|_, _| {});
    let mut peer = Peer::new("2002");
    let scratch = Scratch::new();
    block_on(async {
        connect(&mut bench, &mut peer, true).await;
        let engine = peer.engine();
        let long = format!("sip:{}@192.0.2.1", "7".repeat(3_000));
        let cases: [(&[u8], &[u8], u16); 4] = [
            (b"X\x1b[31mJUNK", b"sip:1001@192.0.2.1", 501),
            (b"FOO", b"sip:\x1b]0;owned\x07@192.0.2.1", 501),
            (b"FOO", long.as_bytes(), 501),
            (b"CANCEL", b"sip:1001@192.0.2.1\x1b[2J", 481),
        ];
        let capture = StderrCapture::start(&scratch);
        peer.send_raw(
            format!("SIP/2.0 299 \x1b[2Jwiped\x07\r\nVia: SIP/2.0/UDP {engine};branch=z9hG4bKstray\r\nFrom: <sip:1001@{engine}>;tag=a\r\nTo: <sip:2002@{engine}>;tag=b\r\nCall-ID: stray@peer\r\nCSeq: 1 OPTIONS\r\nContent-Length: 0\r\n\r\n").as_bytes(),
            engine,
        );
        let mut statuses = Vec::new();
        for (n, (method, uri, _)) in cases.iter().enumerate() {
            let branch = format!("junk{n}");
            peer.send_raw(&request(&peer, engine, method, uri, &branch), engine);
            let response = peer.next(|message| {
                message.status().is_some()
                    && message
                        .header("Via")
                        .is_some_and(|via| via.contains(&branch))
            });
            statuses.push(response.status());
        }
        let captured = capture.finish();
        let expected: Vec<Option<u16>> = cases.iter().map(|case| Some(case.2)).collect();
        assert_eq!(statuses, expected);
        let shown = String::from_utf8_lossy(&captured);
        assert!(
            !captured.iter().any(|byte| *byte == 0x1b || *byte == 0x07),
            "{shown:?}"
        );
        assert!(!shown.contains("unhandled"), "{shown:?}");
        assert!(
            !shown.contains("JUNK") && !shown.contains("owned"),
            "{shown:?}"
        );
        bench.engine.shutdown().await;
    });
}
