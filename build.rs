fn main() {
    glib_build_tools::compile_resources(
        &["data"],
        "data/sprzecior.gresource.xml",
        "sprzecior.gresource",
    );
}
