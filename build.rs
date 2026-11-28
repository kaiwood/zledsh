fn main() {
    println!("cargo:rerun-if-changed=src/locale.c");
    println!("cargo:rerun-if-changed=src/signal_entry.c");
    cc::Build::new()
        .files(["src/locale.c", "src/signal_entry.c"])
        .compile("zledsh_locale");
}
