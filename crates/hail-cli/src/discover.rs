use std::io::{self, Write};
use std::sync::Arc;

use hail_client::wire::{MethodKind, MethodWire, ServerWire};
use hail_core::auth::{AuthClient, AuthDeps, Availability, MemorySecretStore, Server, SignInFlow};
use serde::Serialize;

use crate::config::auth_config;
use crate::exit::Exit;

#[derive(Serialize)]
struct Discovered {
    server: ServerWire,
    methods: Vec<MethodWire>,
}

fn kind(availability: Availability) -> MethodKind {
    match availability {
        Availability::Available(SignInFlow::Challenge) => MethodKind::Challenge,
        Availability::Available(SignInFlow::Browser) => MethodKind::Browser,
        Availability::NeedsNewerVersion => MethodKind::Unsupported,
    }
}

fn describe(server: &Server) -> Discovered {
    let methods = server
        .methods()
        .into_iter()
        .filter_map(|choice| {
            let id = choice.id?;
            Some(MethodWire {
                label: choice.label.unwrap_or_else(|| id.clone()),
                id,
                kind: kind(choice.availability),
            })
        })
        .collect();
    Discovered {
        server: ServerWire {
            domain: server.domain().to_owned(),
            name: server.name().to_owned(),
            dev_mode: server.dev_mode(),
        },
        methods,
    }
}

pub async fn discover(address: &str, allow_loopback_http: bool) -> Exit {
    if allow_loopback_http {
        tracing::warn!("{}", crate::config::LOOPBACK_HTTP_WARNING);
    }
    let deps = AuthDeps::system(Arc::new(MemorySecretStore::new()));
    let client = match AuthClient::new(auth_config(allow_loopback_http), deps) {
        Ok(client) => client,
        Err(error) => {
            eprintln!("hail-cli: the sign-in client did not start: {error}");
            return Exit::of_discovery(&error);
        }
    };
    match client.discover(address).await {
        Ok(server) => match serde_json::to_string(&describe(&server)) {
            Ok(text) => match writeln!(io::stdout(), "{text}") {
                Ok(()) => Exit::Clean,
                Err(_) => Exit::Runtime,
            },
            Err(error) => {
                eprintln!("hail-cli: the answer cannot be encoded: {error}");
                Exit::Runtime
            }
        },
        Err(error) => {
            eprintln!("hail-cli: discovery failed: {error}");
            Exit::of_discovery(&error)
        }
    }
}
