use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const COMMON_MODULES: [&str; 8] = [
    "opus", "libg722", "g711", "srtp", "stun", "turn", "ice", "mwi",
];

struct OpenSsl {
    root: PathBuf,
    include: PathBuf,
    ssl: PathBuf,
    crypto: PathBuf,
}

struct Env {
    third_party: PathBuf,
    out_dir: PathBuf,
    profile: &'static str,
    empty_pkg_config: PathBuf,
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

    let empty_pkg_config = out_dir.join("empty-pkg-config");
    fs::create_dir_all(&empty_pkg_config).expect("cannot create empty pkg-config dir");

    let env = Env {
        third_party,
        out_dir,
        profile,
        empty_pkg_config,
    };

    let modules = module_set(&target_os);
    let openssl = openssl_paths();
    let opus = build_opus(&env);
    let g722 = build_g722(&env);
    let re = build_re(&env, &openssl);
    let baresip = build_baresip(&env, &openssl, &re, &opus, &g722, &modules);
    verify_static_modules(&baresip, &modules);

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
        "linux" => {}
        other => panic!("hail-sip-sys has no module set for target OS {other}"),
    }
    modules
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
    cfg.out_dir(env.out_dir.join(out))
        .profile(env.profile)
        .env("PKG_CONFIG_LIBDIR", &env.empty_pkg_config)
        .env("PKG_CONFIG_PATH", "")
        .define("CMAKE_INSTALL_LIBDIR", "lib")
        .define("CMAKE_FIND_USE_PACKAGE_REGISTRY", "OFF")
        .define("CMAKE_POSITION_INDEPENDENT_CODE", "ON");
    cfg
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
    cc::Build::new()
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
    let build = cfg.build().join("build");
    require_file(&build.join("libbaresip.a"));
    build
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
