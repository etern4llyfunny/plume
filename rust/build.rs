fn main() {
    let mut build = cc::Build::new();
    build.include("..");
    for file in [
        "../plume-ui.c",
        "../plume-popup.c",
        "../plume-notifications.c",
        "../plume-history.c",
        "../plume-startup.c",
        "../plume-sound.c",
        "../plume-mixer.c",
        "../plume-brightness.c",
        "../plume-network.c",
        "../plume-bluetooth.c",
        "../plume-terminal-settings.c",
        "../plume-terminal-input.c",
        "../plume-transfer.c",
        "../plume-display-settings.c",
        "src/popup.c",
        "src/bridge.c",
        "src/terminal.c",
        "src/dock/toplevel.c",
        "../wlr-foreign-toplevel-unstable-v1-protocol.c",
    ] {
        println!("cargo:rerun-if-changed={file}");
        build.file(file);
    }
    for header in [
        "../plume-ui.h",
        "../plume-popup.h",
        "../plume-notifications.h",
        "../plume-history.h",
        "../plume-startup.h",
        "../plume-sound.h",
        "../plume-mixer.h",
        "../plume-network.h",
        "../plume-terminal-settings.h",
        "../plume-terminal-input.h",
        "../plume-transfer.h",
        "../plume-display-settings.h",
        "../wlr-foreign-toplevel-unstable-v1-client-protocol.h",
    ] {
        println!("cargo:rerun-if-changed={header}");
    }

    // Link layer-shell before GTK so it can intercept Wayland calls.
    for name in [
        "gtk4-layer-shell-0",
        "gtk4",
        "gio-unix-2.0",
        "wayland-client",
        "libpulse-mainloop-glib",
        "libnm",
        "vte-2.91-gtk4",
        "libpcre2-8",
    ] {
        let lib = pkg_config::probe_library(name)
            .unwrap_or_else(|error| panic!("Plume requires {name}: {error}"));
        build.includes(lib.include_paths);
    }
    build.compile("plume-ui");
    println!("cargo:rustc-link-lib=m");
}
