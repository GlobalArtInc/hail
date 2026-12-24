use crate::{CoreSettings, HailCore, LogWriter, StateListener, start_core};
use jni_sys::{JNIEnv, jbyteArray, jclass};
use serde_json::Value;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::runtime::Runtime;

static CLIENT: OnceLock<(Runtime, Arc<HailCore>)> = OnceLock::new();
static STATE: Mutex<(Value, bool)> = Mutex::new((Value::Null, false));
struct Sink;
impl LogWriter for Sink {
    fn write(&self, _: String) {}
}
impl StateListener for Sink {
    fn on_message(&self, message: String) {
        let Ok(mut m) = serde_json::from_str::<Value>(&message) else {
            return;
        };
        let mut state = STATE.lock().unwrap();
        if m["type"] == "snapshot" {
            state.0 = m["state"].take();
        } else if let Some(key) = m["slice"].as_str().map(String::from) {
            state.0[key] = m["value"].take();
        } else {
            return;
        }
        state.1 = true;
    }
    fn on_closed(&self) {
        *STATE.lock().unwrap() = (serde_json::json!({"closed":true}), true);
    }
}
fn run(input: String) -> Result<String, Box<dyn std::error::Error>> {
    if let Some(dir) = input.strip_prefix("start ") {
        if CLIENT.get().is_none() {
            let rt = Runtime::new()?;
            let settings = CoreSettings {
                data_dir: dir.into(),
                app_version: "0.1.0".into(),
                sip_ca_files: vec![format!("{dir}/roots.pem")],
                allow_loopback_http: false,
                start_in_background: false,
                direct_push_issuers: vec![],
                cache_dir: None,
            };
            let core = rt.block_on(start_core(settings, Arc::new(Sink), None))?;
            rt.block_on(core.subscribe(Arc::new(Sink)))?;
            CLIENT.set((rt, core)).map_err(|_| "already_running")?;
        }
        STATE.lock().unwrap().1 = true;
        return Ok("null".into());
    }
    let (rt, core) = CLIENT.get().ok_or("offline")?;
    if input == "poll" {
        let mut state = STATE.lock().unwrap();
        return Ok(if std::mem::take(&mut state.1) {
            state.0.to_string()
        } else {
            String::new()
        });
    }
    Ok(rt.block_on(core.execute(input))?)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_dev_globalart_hail_Main_exchange(
    env: *mut JNIEnv,
    _: jclass,
    input: jbyteArray,
) -> jbyteArray {
    unsafe {
        let j = &**env;
        let n = j.GetArrayLength.unwrap()(env, input);
        let mut bytes = vec![0u8; n as usize];
        j.GetByteArrayRegion.unwrap()(env, input, 0, n, bytes.as_mut_ptr().cast());
        let reply = std::panic::catch_unwind(|| match run(String::from_utf8(bytes).unwrap()) {
            Ok(s) => s,
            Err(e) => format!("!{e}"),
        })
        .unwrap_or_else(|_| "!internal".into());
        let n = reply.len() as i32;
        let out = j.NewByteArray.unwrap()(env, n);
        if !out.is_null() {
            j.SetByteArrayRegion.unwrap()(env, out, 0, n, reply.as_ptr().cast());
        }
        out
    }
}
