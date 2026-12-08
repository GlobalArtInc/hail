# Hail

Hail is an open-source business softphone with a server that every organisation deploys itself. A
user installs the app, enters the address of their organisation's server, signs in with whatever
method that server offers, and receives ready-to-use SIP accounts. Hail works with any
standards-compliant SIP PBX. It is not a PBX and not a hosted service.

## Status

In development. The repository currently holds the design documents and the build and CI skeleton;
the server, client core and apps are being added slice by slice.

## Documentation

- [docs/FEATURES.md](docs/FEATURES.md): feature inventory and priorities.
- [docs/DESIGN.md](docs/DESIGN.md): system overview, client architecture, security, decisions.
- [docs/SERVER.md](docs/SERVER.md): server, authentication, provisioning, push, deployment.
- [docs/ROADMAP.md](docs/ROADMAP.md): stages, slicing, test strategy.
- [docs/CLI.md](docs/CLI.md): the scriptable command line client `hail-cli`.
- [docs/I18N.md](docs/I18N.md): interface languages, catalogues and how to translate.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT, see [LICENSE](LICENSE). Licence texts of third-party components: [THIRD_PARTY_LICENSES_SERVER.md](THIRD_PARTY_LICENSES_SERVER.md) (server image, also at `/console/licenses.txt` and in `/usr/share/doc/hail/`), [THIRD_PARTY_LICENSES_DESKTOP.md](THIRD_PARTY_LICENSES_DESKTOP.md) (desktop app), [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) (native components).
