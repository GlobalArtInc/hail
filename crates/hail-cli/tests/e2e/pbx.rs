use std::process::Command;

use crate::sip::{self, Message};

pub struct Pbx {
    container: String,
}

impl Pbx {
    pub fn new(container: &str) -> Pbx {
        Pbx {
            container: container.to_owned(),
        }
    }

    pub fn contact(&self, user: &str) -> Option<String> {
        let output = Command::new("podman")
            .args([
                "exec",
                &self.container,
                "asterisk",
                "-rx",
                "pjsip show contacts",
            ])
            .output()
            .expect("podman exec for the Asterisk console");
        assert!(
            output.status.success(),
            "asterisk -rx pjsip show contacts failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
        let marker = format!("{user}/sip:");
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .find(|line| line.trim_start().starts_with("Contact:") && line.contains(&marker))
            .map(str::to_owned)
    }

    pub fn log(&self) -> String {
        let output = Command::new("podman")
            .args(["logs", &self.container])
            .output()
            .expect("podman logs for Asterisk");
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        sip::clean(&text)
    }

    pub fn registers(&self, user: &str) -> Vec<Message> {
        let marker = format!("sip:{user}@");
        sip::messages(&self.log())
            .into_iter()
            .filter(|message| {
                message.is_request("REGISTER")
                    && message.header("To").is_some_and(|to| to.contains(&marker))
            })
            .collect()
    }

    pub fn unregisters(&self, user: &str) -> usize {
        self.registers(user)
            .iter()
            .filter(|message| {
                message.header("Expires") == Some("0")
                    || message
                        .header("Contact")
                        .is_some_and(|contact| contact.contains("expires=0"))
            })
            .count()
    }

    pub fn accepted_registers(&self, user: &str) -> usize {
        let marker = format!("sip:{user}@");
        sip::messages(&self.log())
            .into_iter()
            .filter(|message| {
                message.status() == Some(200)
                    && message
                        .header("CSeq")
                        .is_some_and(|cseq| cseq.ends_with("REGISTER"))
                    && message.header("To").is_some_and(|to| to.contains(&marker))
            })
            .count()
    }

    pub fn invites(&self, target: &str) -> usize {
        sip::messages(&self.log())
            .into_iter()
            .filter(|message| {
                message.is_request("INVITE") && message.start.contains(&format!("sip:{target}@"))
            })
            .count()
    }
}
