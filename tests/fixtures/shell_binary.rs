use std::path::PathBuf;

pub(crate) const OVERRIDE: &str = "ZLEDSH_TEST_BINARY";

pub(crate) fn path() -> PathBuf {
    let path = std::env::var_os(OVERRIDE)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_zledsh")));
    assert!(path.is_absolute(), "{OVERRIDE} must be an absolute path");
    path
}
