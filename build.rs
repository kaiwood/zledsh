fn main() {
    println!("cargo:rerun-if-changed=src/locale.c");
    cc::Build::new()
        .file("src/locale.c")
        .compile("zledsh_locale");
}
