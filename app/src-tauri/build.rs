fn main() {
    tauri_build::build();
    sentry_dsn();
}

/// Where reports go: the Sentry DSN from `DTS_SENTRY_DSN` or the untracked `eng/sentry.dsn`, compiled in as
/// `DTS_SENTRY_DSN_BUILT`. Neither is in the repository; a build without one cannot send reports. The value is
/// never printed (only cargo's own output file in the target folder holds it), and this runs last, so a failure
/// elsewhere in the build script cannot show it.
fn sentry_dsn() {
    println!("cargo:rerun-if-env-changed=DTS_SENTRY_DSN");
    // The folder, not the file: a file that doesn't exist would make cargo run this script on every build.
    println!("cargo:rerun-if-changed=../../eng");
    let from_env = std::env::var("DTS_SENTRY_DSN").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let dsn = from_env.or_else(|| {
        std::fs::read_to_string("../../eng/sentry.dsn").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    });
    let Some(dsn) = dsn else { return };
    let ok = dsn.starts_with("https://") && dsn.contains('@') && dsn.contains(".sentry.io/");
    if !ok {
        panic!("the Sentry DSN (DTS_SENTRY_DSN or eng/sentry.dsn) is not an https://…@….sentry.io/… address");
    }
    println!("cargo:rustc-env=DTS_SENTRY_DSN_BUILT={dsn}");
}
