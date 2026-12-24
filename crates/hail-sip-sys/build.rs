use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

const COMMON_MODULES: [&str; 11] = [
    "opus", "libg722", "g711", "auconv", "auresamp", "aufile", "srtp", "stun", "turn", "mwi",
    "uuid",
];

const TMR_LAYOUT_64: [(&str, usize); 8] = [
    ("HAIL_TMR_SIZE", 80),
    ("HAIL_TMR_LE", 0),
    ("HAIL_TMR_LLOCK", 32),
    ("HAIL_TMR_TH", 40),
    ("HAIL_TMR_ARG", 48),
    ("HAIL_TMR_JFS", 56),
    ("HAIL_TMR_FILE", 64),
    ("HAIL_TMR_LINE", 72),
];

struct OpenSsl {
    root: PathBuf,
    include: PathBuf,
    ssl: PathBuf,
    crypto: PathBuf,
}

struct AppleTarget {
    deployment_env: &'static str,
    deployment_target: String,
    sdk: Option<IosSdk>,
}

struct IosSdk {
    name: &'static str,
    architecture: &'static str,
}

struct Env {
    third_party: PathBuf,
    out_dir: PathBuf,
    profile: &'static str,
    empty_pkg_config: PathBuf,
    apple: Option<AppleTarget>,
    openssl_root: PathBuf,
}

fn main() {
    let manifest_dir = PathBuf::from(required_env("CARGO_MANIFEST_DIR"));
    let third_party = manifest_dir
        .join("..")
        .join("..")
        .join("third_party")
        .canonicalize()
        .expect("third_party directory not found next to crates/");
    let out_dir = PathBuf::from(required_env("OUT_DIR"));
    let target_os = required_env("CARGO_CFG_TARGET_OS");
    let profile = if env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some() {
        "Debug"
    } else {
        "Release"
    };

    for dir in ["re", "baresip", "opus", "libg722"] {
        println!("cargo:rerun-if-changed={}", third_party.join(dir).display());
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/shim.c");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    println!("cargo:rerun-if-env-changed=IPHONEOS_DEPLOYMENT_TARGET");
    println!("cargo:rerun-if-env-changed=NM");

    let apple = apple_target(&target_os);
    let openssl = openssl_paths();

    let empty_pkg_config = out_dir.join("empty-pkg-config");
    fs::create_dir_all(&empty_pkg_config).expect("cannot create empty pkg-config dir");

    let env = Env {
        third_party,
        out_dir,
        profile,
        empty_pkg_config,
        apple,
        openssl_root: openssl.root.clone(),
    };

    let modules = module_set(&target_os);
    let opus = build_opus(&env);
    let g722 = build_g722(&env);
    let re = build_re(&env, &openssl);
    let baresip = build_baresip(&env, &openssl, &re, &opus, &g722, &modules);
    verify_static_modules(&baresip, &modules);
    verify_openssl_enabled(&env.out_dir.join("re").join("build"));
    verify_openssl_enabled(&baresip);
    verify_libre_links_openssl(&re.join("lib").join("libre.a"));
    build_shim(&env, &re);

    println!("cargo:rustc-link-search=native={}", baresip.display());
    println!(
        "cargo:rustc-link-search=native={}",
        re.join("lib").display()
    );
    println!(
        "cargo:rustc-link-search=native={}",
        opus.join("lib").display()
    );
    println!("cargo:rustc-link-search=native={}", g722.display());
    println!("cargo:rustc-link-lib=static=baresip");
    println!("cargo:rustc-link-lib=static=re");
    println!("cargo:rustc-link-lib=static=opus");
    println!("cargo:rustc-link-lib=static=g722");
    system_libs(&target_os);

    println!(
        "cargo:include={}",
        env.third_party.join("baresip").join("include").display()
    );
    println!(
        "cargo:re_include={}",
        re.join("include").join("re").display()
    );
}

fn required_env(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

fn module_set(target_os: &str) -> Vec<&'static str> {
    let mut modules = COMMON_MODULES.to_vec();
    match target_os {
        "macos" => modules.push("coreaudio"),
        "android" => modules.push("aaudio"),
        "ios" => modules.push("audiounit"),
        "linux" => {}
        other => panic!("hail-sip-sys has no module set for target OS {other}"),
    }
    modules
}

fn apple_target(target_os: &str) -> Option<AppleTarget> {
    match target_os {
        "macos" => Some(AppleTarget {
            deployment_env: "MACOSX_DEPLOYMENT_TARGET",
            deployment_target: deployment_target("MACOSX_DEPLOYMENT_TARGET"),
            sdk: None,
        }),
        "ios" => Some(AppleTarget {
            deployment_env: "IPHONEOS_DEPLOYMENT_TARGET",
            deployment_target: deployment_target("IPHONEOS_DEPLOYMENT_TARGET"),
            sdk: Some(ios_sdk()),
        }),
        _ => None,
    }
}

fn ios_sdk() -> IosSdk {
    let architecture = match required_env("CARGO_CFG_TARGET_ARCH").as_str() {
        "aarch64" => "arm64",
        other => panic!("hail-sip-sys builds iOS only for aarch64, not {other}"),
    };
    let name = match env::var("CARGO_CFG_TARGET_ABI")
        .unwrap_or_default()
        .as_str()
    {
        "" => "iphoneos",
        "sim" => "iphonesimulator",
        other => panic!("hail-sip-sys has no iOS SDK for target ABI {other}"),
    };
    IosSdk { name, architecture }
}

fn deployment_target(variable: &str) -> String {
    if let Some(value) = env::var(variable).ok().filter(|v| !v.is_empty()) {
        return value;
    }
    let rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());
    let target = required_env("TARGET");
    let output = Command::new(&rustc)
        .args(["--print", "deployment-target", "--target", &target])
        .output()
        .unwrap_or_else(|e| panic!("cannot run {rustc}: {e}"));
    if !output.status.success() {
        panic!("{rustc} --print deployment-target failed for {target}");
    }
    let text = String::from_utf8(output.stdout).expect("rustc printed non-UTF-8 output");
    let value = text
        .trim()
        .strip_prefix(variable)
        .and_then(|rest| rest.strip_prefix('='))
        .unwrap_or_else(|| panic!("unexpected rustc deployment target output: {text}"))
        .to_owned();
    println!(
        "cargo:warning={variable} is not set: vendored C code targets the rustc default {value}, but openssl-sys does not receive it and builds OpenSSL with its own default; set {variable} for consistent artifacts"
    );
    value
}

fn c_build(env: &Env) -> cc::Build {
    let mut build = cc::Build::new();
    build
        .flag(format!(
            "-ffile-prefix-map={}=third_party",
            env.third_party.display()
        ))
        .flag(format!(
            "-ffile-prefix-map={}=openssl",
            env.openssl_root.display()
        ))
        .flag(format!("-ffile-prefix-map={}=out", env.out_dir.display()));
    if let Some(apple) = &env.apple {
        build.env(apple.deployment_env, &apple.deployment_target);
    }
    build
}

fn openssl_paths() -> OpenSsl {
    let root = PathBuf::from(env::var("DEP_OPENSSL_ROOT").unwrap_or_else(|_| {
        panic!(
            "openssl-sys did not report a vendored OpenSSL root; OPENSSL_NO_VENDOR is not supported"
        )
    }));
    let include = PathBuf::from(required_env("DEP_OPENSSL_INCLUDE"));
    let lib = ["lib", "lib64"]
        .iter()
        .map(|d| root.join(d))
        .find(|d| d.join("libssl.a").is_file() && d.join("libcrypto.a").is_file())
        .unwrap_or_else(|| {
            panic!(
                "static OpenSSL libraries not found under {}",
                root.display()
            )
        });
    OpenSsl {
        ssl: lib.join("libssl.a"),
        crypto: lib.join("libcrypto.a"),
        root,
        include,
    }
}

fn cmake_config(env: &Env, source: &str, out: &str) -> cmake::Config {
    let mut cfg = cmake::Config::new(env.third_party.join(source));
    cfg.init_c_cfg(c_build(env));
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        cfg.define("ANDROID_ABI", "arm64-v8a")
            .define("ANDROID_PLATFORM", "android-29")
            .define("ANDROID_SUPPORT_FLEXIBLE_PAGE_SIZES", "ON");
    }
    if let Some(apple) = &env.apple {
        cfg.define("CMAKE_OSX_DEPLOYMENT_TARGET", &apple.deployment_target)
            .env(apple.deployment_env, &apple.deployment_target);
        if let Some(sdk) = &apple.sdk {
            cfg.define("CMAKE_OSX_SYSROOT", sdk.name)
                .define("CMAKE_OSX_ARCHITECTURES", sdk.architecture)
                .define("CMAKE_MACOSX_BUNDLE", "OFF");
        }
    }
    cfg.out_dir(env.out_dir.join(out))
        .profile(env.profile)
        .env("PKG_CONFIG_LIBDIR", &env.empty_pkg_config)
        .env("PKG_CONFIG_PATH", "")
        .define("CMAKE_INSTALL_LIBDIR", "lib")
        .define("CMAKE_FIND_USE_PACKAGE_REGISTRY", "OFF")
        .define("CMAKE_POSITION_INDEPENDENT_CODE", "ON");
    cfg
}

fn harden(cfg: &mut cmake::Config, env: &Env) {
    cfg.cflag("-fstack-protector-strong");
    if env.profile == "Release" {
        cfg.cflag("-U_FORTIFY_SOURCE").cflag("-D_FORTIFY_SOURCE=2");
    }
}

fn re_options(cfg: &mut cmake::Config, openssl: &OpenSsl) {
    cfg.define("USE_OPENSSL", "ON")
        .define("USE_MBEDTLS", "OFF")
        .define("CMAKE_DISABLE_FIND_PACKAGE_ZLIB", "ON")
        .define("OPENSSL_USE_STATIC_LIBS", "TRUE")
        .define("OPENSSL_ROOT_DIR", &openssl.root)
        .define("OPENSSL_INCLUDE_DIR", &openssl.include)
        .define("OPENSSL_SSL_LIBRARY", &openssl.ssl)
        .define("OPENSSL_CRYPTO_LIBRARY", &openssl.crypto);
}

fn build_opus(env: &Env) -> PathBuf {
    let mut cfg = cmake_config(env, "opus", "opus");
    cfg.define("OPUS_BUILD_SHARED_LIBRARY", "OFF")
        .define("OPUS_BUILD_TESTING", "OFF")
        .define("OPUS_BUILD_PROGRAMS", "OFF")
        .define("OPUS_DRED", "OFF")
        .define("OPUS_OSCE", "OFF")
        .define("OPUS_INSTALL_PKG_CONFIG_MODULE", "OFF")
        .define("OPUS_INSTALL_CMAKE_CONFIG_MODULE", "OFF");
    let install = cfg.build();
    require_file(&install.join("lib").join("libopus.a"));
    install
}

fn build_g722(env: &Env) -> PathBuf {
    let src = env.third_party.join("libg722");
    let out = env.out_dir.join("g722");
    fs::create_dir_all(&out).expect("cannot create g722 output dir");
    c_build(env)
        .files([src.join("g722_encode.c"), src.join("g722_decode.c")])
        .include(&src)
        .warnings(false)
        .cargo_metadata(false)
        .out_dir(&out)
        .compile("g722");
    require_file(&out.join("libg722.a"));
    out
}

fn build_re(env: &Env, openssl: &OpenSsl) -> PathBuf {
    let mut cfg = cmake_config(env, "re", "re");
    cfg.define("LIBRE_BUILD_SHARED", "OFF")
        .define("LIBRE_BUILD_STATIC", "ON");
    re_options(&mut cfg, openssl);
    harden(&mut cfg, env);
    let install = cfg.build();
    require_file(&install.join("lib").join("libre.a"));
    install
}

fn build_baresip(
    env: &Env,
    openssl: &OpenSsl,
    re: &Path,
    opus: &Path,
    g722: &Path,
    modules: &[&str],
) -> PathBuf {
    let mut cfg = cmake_config(env, "baresip", "baresip");
    cfg.define("STATIC", "ON")
        .define("CMAKE_INSTALL_PREFIX", "/nonexistent")
        .define("MODULES", modules.join(";"))
        .define("re_DIR", env.third_party.join("re").join("cmake"))
        .define("RE_INCLUDE_DIR", re.join("include").join("re"))
        .define("RE_LIBRARY", re.join("lib").join("libre.a"))
        .define("OPUS_INCLUDE_DIR", opus.join("include"))
        .define("OPUS_LIBRARY", opus.join("lib").join("libopus.a"))
        .define("LIBG722_INCLUDE_DIR", env.third_party.join("libg722"))
        .define("LIBG722_LIBRARY", g722.join("libg722.a"))
        .build_target("baresip");
    re_options(&mut cfg, openssl);
    harden(&mut cfg, env);
    let build = cfg.build().join("build");
    require_file(&build.join("libbaresip.a"));
    build
}

fn build_shim(env: &Env, re: &Path) {
    let pointer_width = required_env("CARGO_CFG_TARGET_POINTER_WIDTH");
    if pointer_width != "64" {
        panic!("the struct tmr mirror is checked for 64-bit targets only, not {pointer_width}-bit");
    }
    let out = env.out_dir.join("shim");
    fs::create_dir_all(&out).expect("cannot create shim output dir");
    let mut build = c_build(env);
    build
        .file("src/shim.c")
        .include(re.join("include").join("re"))
        .include(env.third_party.join("baresip").join("include"))
        .out_dir(&out);
    for (name, value) in TMR_LAYOUT_64 {
        build.define(name, value.to_string().as_str());
    }
    build.compile("hail_sip_shim");
}

fn verify_static_modules(baresip_build: &Path, modules: &[&str]) {
    let table_path = baresip_build.join("src").join("static.c");
    let table = fs::read_to_string(&table_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", table_path.display()));
    let built: Vec<&str> = table
        .lines()
        .filter_map(|l| l.trim().strip_prefix("&exports_"))
        .filter_map(|l| l.strip_suffix(','))
        .collect();
    let mut want: Vec<&str> = modules.to_vec();
    let mut have = built.clone();
    want.sort_unstable();
    have.sort_unstable();
    if want != have {
        panic!("baresip static module table mismatch: requested {want:?}, built {have:?}");
    }
}

fn verify_openssl_enabled(build_dir: &Path) {
    let cache_path = build_dir.join("CMakeCache.txt");
    let cache = fs::read_to_string(&cache_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", cache_path.display()));
    if !cache.lines().any(|l| l.trim() == "USE_OPENSSL:BOOL=ON") {
        panic!(
            "{} does not have USE_OPENSSL:BOOL=ON; TLS, DTLS and SRTP would be stubs",
            cache_path.display()
        );
    }
}

fn verify_libre_links_openssl(libre: &Path) {
    let nm = env::var("NM").unwrap_or_else(|_| "nm".to_owned());
    let output = match Command::new(&nm).arg(libre).output() {
        Ok(output) => output,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            println!(
                "cargo:warning={nm} not found; skipping the check that libre.a references SSL_CTX_new"
            );
            return;
        }
        Err(e) => panic!("cannot run {nm}: {e}"),
    };
    if !output.status.success() {
        panic!("{nm} {} failed", libre.display());
    }
    let symbols = String::from_utf8_lossy(&output.stdout);
    let references_ssl = symbols.lines().any(|line| {
        let mut fields = line.split_whitespace().rev();
        let name = fields.next().unwrap_or_default();
        let kind = fields.next().unwrap_or_default();
        kind == "U" && name.trim_start_matches('_') == "SSL_CTX_new"
    });
    if !references_ssl {
        panic!("libre.a does not reference SSL_CTX_new; it was built without OpenSSL");
    }
}

fn system_libs(target_os: &str) {
    match target_os {
        "macos" => {
            for fw in [
                "SystemConfiguration",
                "CoreFoundation",
                "CoreAudio",
                "AudioToolbox",
            ] {
                println!("cargo:rustc-link-lib=framework={fw}");
            }
            println!("cargo:rustc-link-lib=dylib=resolv");
        }
        "android" => {
            for lib in ["aaudio", "log", "android", "m", "dl", "z"] {
                println!("cargo:rustc-link-lib=dylib={lib}");
            }
        }
        "ios" => {
            for fw in ["CoreFoundation", "CoreAudio", "AudioToolbox"] {
                println!("cargo:rustc-link-lib=framework={fw}");
            }
            println!("cargo:rustc-link-lib=dylib=resolv");
        }
        "linux" => {
            for lib in ["resolv", "m", "pthread", "dl"] {
                println!("cargo:rustc-link-lib=dylib={lib}");
            }
        }
        other => panic!("hail-sip-sys has no system libraries for target OS {other}"),
    }
}

fn require_file(path: &Path) {
    if !path.is_file() {
        panic!("expected build output {} is missing", path.display());
    }
}
