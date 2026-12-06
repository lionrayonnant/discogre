fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows();
        return;
    }
    if let Err(e) = pkg_config::Config::new()
        .atleast_version("6.1")
        .probe("dvdread")
    {
        panic!(
            "libdvdread >= 6.1 introuvable ({e}).\n\
             Installez-la : Arch `pacman -S libdvdread`, \
             Debian/Ubuntu `apt install libdvdread-dev pkg-config`, \
             Fedora `dnf install libdvdread-devel`."
        );
    }
}

/// Windows : `DVDREAD_LIB_DIR` (dossier contenant `dvdread.lib`), sinon vcpkg
/// (`vcpkg install libdvdread:x64-windows`, `VCPKG_ROOT` défini).
fn windows() {
    println!("cargo:rerun-if-env-changed=DVDREAD_LIB_DIR");
    if let Ok(dir) = std::env::var("DVDREAD_LIB_DIR") {
        println!("cargo:rustc-link-search=native={dir}");
        println!("cargo:rustc-link-lib=dvdread");
        return;
    }
    if let Err(e) = vcpkg::Config::new().find_package("libdvdread") {
        panic!(
            "libdvdread introuvable ({e}).\n\
             Installez-la avec vcpkg : `vcpkg install libdvdread:x64-windows` \
             puis définissez VCPKG_ROOT, ou indiquez le dossier de `dvdread.lib` \
             dans DVDREAD_LIB_DIR."
        );
    }
}
