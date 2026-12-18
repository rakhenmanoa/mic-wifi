//! Bibliothèque partagée entre l'exécutable de bureau (src/main.rs) et le
//! portage Android (android/CMakeLists.txt via CXX-Qt/Corrosion).

pub mod audio;
pub mod bridge;
pub mod cli;
pub mod discovery;
pub mod feedback;
pub mod platform;
pub mod protocol;
pub mod theme;

/// Initialise les options CLI/paramètres côté Android. Les applications
/// Android ne reçoivent normalement aucun argument : on garde alors les
/// valeurs par défaut.
#[no_mangle]
pub extern "C" fn mic_wifi_cli_init() {
    if let Ok(cli::ParseResult::Run(options)) = cli::parse(std::env::args()) {
        cli::install(options);
    }
}

/// Variante Android : les options arrivent dans une chaîne séparée par des
/// espaces (extra d'Intent `mic_wifi_args`, voir android/main.cpp). Une chaîne
/// nulle, vide ou invalide laisse les valeurs par défaut.
///
/// # Safety
/// `args` doit être nul ou pointer vers une chaîne C terminée par un octet nul.
#[no_mangle]
pub unsafe extern "C" fn mic_wifi_cli_init_with(args: *const std::ffi::c_char) {
    if args.is_null() {
        return;
    }
    let text = unsafe { std::ffi::CStr::from_ptr(args) }.to_string_lossy();
    let argv =
        std::iter::once("mic-wifi".to_string()).chain(text.split_whitespace().map(str::to_string));
    match cli::parse(argv) {
        Ok(cli::ParseResult::Run(options)) => cli::install(options),
        Ok(_) => {}
        Err(error) => eprintln!("mic-wifi: options ignorées : {error}"),
    }
}

/// Fournit à CPAL (backend Oboe/Android) le JavaVM et le Context Android.
/// CPAL lit ces pointeurs via le crate `ndk_context`, qui doit être initialisé
/// avant le premier accès audio.
#[cfg(target_os = "android")]
#[no_mangle]
pub unsafe extern "C" fn mic_wifi_set_android_context(
    java_vm: *mut std::ffi::c_void,
    context: *mut std::ffi::c_void,
) {
    if java_vm.is_null() || context.is_null() {
        return;
    }
    unsafe {
        ndk_context::initialize_android_context(java_vm, context);
    }
}
