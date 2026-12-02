# hail-proto

Shared wire types for Hail clients and servers: discovery, OAuth requests and responses, the
provisioning profile, devices, credentials and events. The JSON Schemas and the OpenAPI document in
`schema/` are generated from these types with `cargo run -p hail-proto --bin export-schemas`.

## Rules for callers

- Servers decode `/oauth/*` form bodies with `FormBody::from_form`, never with a generic form
  extractor such as axum `Form<T>` or a direct `serde_urlencoded` call. Only `from_form` rejects
  repeated parameters and values that are not UTF-8. The other request rules (PKCE on the first
  challenge request, field names, empty values counted as absent) hold on every serde path.
- Servers limit the size of request bodies before decoding them; this crate does not.
- Clients call `DiscoveryDocument::verify_source` with the final URL the discovery document was
  fetched from, after redirects, and build endpoint addresses with `DiscoveryDocument::endpoint_url`,
  never by joining strings.
