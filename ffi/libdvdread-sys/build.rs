fn main() {
    println!("cargo:rerun-if-env-changed=DISCOGRE_FFI_NO_LINK");
    // Vérification croisée (`cargo clippy --target …-windows-gnu` depuis Linux) :
    // aucune bibliothèque cible disponible, on n'émet pas de directive de liaison.
    if std::env::var_os("DISCOGRE_FFI_NO_LINK").is_some() {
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
             Fedora `dnf install libdvdread-devel`, \
             Windows (MSYS2 UCRT64) `pacman -S mingw-w64-ucrt-x86_64-libdvdread mingw-w64-ucrt-x86_64-pkgconf`."
        );
    }
}
