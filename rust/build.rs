fn main() {
    // Link layer-shell before GTK so it can intercept Wayland calls.
    // Zero C source files are compiled: every Plume module is pure Rust.
    for name in [
        "gtk4-layer-shell-0",
        "gtk4",
        "pangocairo",
        "gio-unix-2.0",
        "wayland-client",
        "libpulse-mainloop-glib",
        "libpulse",
        "libnm",
        "vte-2.91-gtk4",
        "libpcre2-8",
    ] {
        pkg_config::probe_library(name)
            .unwrap_or_else(|error| panic!("Plume requires {name}: {error}"));
    }
}
