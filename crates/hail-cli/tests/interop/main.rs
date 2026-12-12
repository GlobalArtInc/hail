mod cli;
mod farend;
mod podman;
mod record;
mod scenarios;
mod settings;
mod sip;
mod skips;
mod wav;
mod world;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

use settings::Settings;
use world::{Pbx, World};

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else {
        "the scenario panicked".to_owned()
    }
}

fn execute(pbx: Pbx, scenario: &str, run: fn(&mut World)) {
    let settings = Settings::load();
    let started = Instant::now();
    if let Some(reason) = skips::reason(pbx, scenario) {
        let outcome = record::Outcome {
            pbx: pbx.name(),
            scenario,
            status: record::SKIP,
            reason,
            detail: &[],
            seconds: 0.0,
        };
        record::write(&settings.report_dir, &outcome, &[]);
        return;
    }
    let report_dir = settings.report_dir.clone();
    let mut world = World::new(pbx, settings);
    let result = catch_unwind(AssertUnwindSafe(|| run(&mut world)));
    let seconds = started.elapsed().as_secs_f64();
    match result {
        Ok(()) => {
            let outcome = record::Outcome {
                pbx: pbx.name(),
                scenario,
                status: record::PASS,
                reason: "",
                detail: &world.notes,
                seconds,
            };
            record::write(&report_dir, &outcome, &[]);
        }
        Err(payload) => {
            let reason = sip::redact(&panic_text(payload.as_ref()));
            let outcome = record::Outcome {
                pbx: pbx.name(),
                scenario,
                status: record::FAIL,
                reason: reason.trim(),
                detail: &world.notes,
                seconds,
            };
            record::write(&report_dir, &outcome, &world.artifacts());
            panic!("{}: {}: {}", pbx.name(), scenario, reason.trim());
        }
    }
}

macro_rules! scenario {
    ($pbx:expr, $name:ident) => {
        #[test]
        #[ignore = "needs the interop lab: run scripts/interop-tests.sh"]
        fn $name() {
            execute($pbx, stringify!($name), scenarios::$name);
        }
    };
}

macro_rules! pbx_tests {
    ($module:ident, $pbx:expr) => {
        mod $module {
            use super::*;

            scenario!($pbx, register);
            scenario!($pbx, outbound_call);
            scenario!($pbx, inbound_call);
            scenario!($pbx, hold_resume);
            scenario!($pbx, dtmf_rfc4733);
            scenario!($pbx, dtmf_sip_info);
            scenario!($pbx, dtmf_inband);
            scenario!($pbx, blind_transfer);
            scenario!($pbx, attended_transfer);
            scenario!($pbx, srtp_sdes);
        }
    };
}

pbx_tests!(asterisk, Pbx::Asterisk);
pbx_tests!(freeswitch, Pbx::FreeSwitch);
pbx_tests!(kamailio, Pbx::Kamailio);
