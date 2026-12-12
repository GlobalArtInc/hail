use crate::world::Pbx;

const NO_SIP_INFO: &str = "hail-cli cannot select SIP INFO: a manual account always uses the RFC 4733 mode (manual_create has no DTMF field); the engine supports SIP INFO and the hail-sip lab tests cover it";
const NO_INBAND: &str = "the engine has no in-band DTMF: the profile value inband maps to the engine's automatic mode, and hail-cli cannot select it for a manual account";
const FREESWITCH_HOLD: &str = "one FreeSWITCH profile cannot do both: by default a hold stays on the leg of the holder (FreeSWITCH answers sendonly with recvonly and sends nothing to the far end of a bridged call); with proxy-hold=true the far end gets the hold re-INVITE, but then an attended transfer leaves the far end held and the transfer target hears nothing; needs a second profile with proxy-hold, see the questions of the T1 report";

const KAMAILIO_ATTENDED: &str = "needs a product change, see the questions of the T1 report: the far end (baresip) makes the replacing call itself through Kamailio, and hail-cli as the target of an INVITE with Replaces drops the replaced call and then answers the new one 486 Busy Here";

pub fn reason(pbx: Pbx, scenario: &str) -> Option<&'static str> {
    match (pbx, scenario) {
        (_, "dtmf_sip_info") => Some(NO_SIP_INFO),
        (_, "dtmf_inband") => Some(NO_INBAND),
        (Pbx::FreeSwitch, "hold_resume") => Some(FREESWITCH_HOLD),
        (Pbx::Kamailio, "attended_transfer") => Some(KAMAILIO_ATTENDED),
        _ => None,
    }
}
