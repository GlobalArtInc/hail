fn main() {
    println!("cargo:rerun-if-changed=migrations");
    if std::env::var_os("CARGO_FEATURE_CONSOLE_EMBED").is_some() {
        println!("cargo:rerun-if-changed=../../console/dist");
    }
}
