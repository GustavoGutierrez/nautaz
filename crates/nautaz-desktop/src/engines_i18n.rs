//! Specs 055–057: strings of Settings › «Motores web», the empty state without an engine
//! and the actions that need one. One table with both languages per key: a key without one
//! of them does not compile.

use crate::i18n::Locale;

macro_rules! strings {
    ($name:ident, $tr:ident; $($key:ident: $es:literal, $en:literal;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name { $($key),* }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$key),*];
        }

        pub fn $tr(locale: Locale, key: $name) -> &'static str {
            match (locale, key) {
                $((Locale::Es, $name::$key) => $es, (Locale::En, $name::$key) => $en,)*
            }
        }
    };
}
pub(crate) use strings;

/// [`tr_eng`] with `{n}` replaced.
pub fn tr_eng_n(locale: Locale, key: EngKey, n: impl std::fmt::Display) -> String {
    tr_eng(locale, key).replace("{n}", &n.to_string())
}

strings! {
    EngKey, tr_eng;

    // Without an engine.
    EmptyTitle: "Nautaz está listo. Falta un motor para abrir páginas.",
        "Nautaz is ready. It needs an engine to open pages.";
    EmptyBody: "Puedes conectar tu agente ahora e instalar el motor después.",
        "You can connect your agent now and install the engine later.";
    EmptyRestartTitle: "El motor está instalado. Falta reiniciar Nautaz.",
        "The engine is installed. Nautaz needs to restart.";
    EmptyProblemTitle: "El motor instalado no se puede usar.",
        "The installed engine cannot be used.";
    // After the Debian package that had it inside.
    FromFull: "El paquete .deb de Nautaz ya no trae Chromium dentro. Instálalo aquí para abrir páginas. Tus ajustes y perfiles se conservan.",
        "The Nautaz .deb package no longer has Chromium inside. Install it here to open pages. Your settings and profiles are kept.";
    InstallEngine: "Instalar motor", "Install engine";
    ManageEngines: "Motores web", "Web engines";
    NeedsEngine: "Necesita un motor web y no hay ninguno instalado.",
        "This needs a web engine and none is installed.";
    NeedsRestart: "El motor instalado se usará al reiniciar Nautaz.",
        "The installed engine will be used after restarting Nautaz.";
    NeedsRepair: "El motor instalado no se puede usar.",
        "The installed engine cannot be used.";

    NeedsChromium: "La ventana necesita Chromium. Firefox ya está instalado, para pruebas y servidor.",
        "The window needs Chromium. Firefox is installed, for tests and server.";

    // The section.
    Intro: "Los motores son los navegadores con los que Nautaz abre páginas. Todos son opcionales y ninguno se instala sin que lo pidas.",
        "Engines are the browsers Nautaz opens pages with. All of them are optional and none is installed unless you ask.";
    Recommended: "Recomendado", "Recommended";
    RecommendedWhy: "Es el que admite más funciones de Nautaz.",
        "It supports the most Nautaz features.";
    Experimental: "Experimental", "Experimental";
    OtherEngines: "Otros motores", "Other engines";
    NotAvailable: "Aún no disponible en Nautaz", "Not available in Nautaz yet";
    WebkitNote: "WebKit no es Safari: Safari se prueba aparte.",
        "WebKit is not Safari: Safari is tested separately.";
    FirefoxWhat: "El navegador Firefox, para probar páginas en otro motor. Admite menos funciones que Chromium y no muestra la página en vivo: su panel enseña la última captura.",
        "The Firefox browser, to test pages in another engine. It supports fewer features than Chromium and does not show the page live: its panel shows the last capture.";
    FirefoxNotice: "Se descarga de Mozilla sin modificar. Firefox es una marca de la Mozilla Foundation en EE. UU. y otros países; Nautaz no está afiliado a Mozilla.",
        "Downloaded from Mozilla, unmodified. Firefox is a trademark of the Mozilla Foundation in the U.S. and other countries; Nautaz is not affiliated with Mozilla.";
    FirefoxReduced: "En este sistema Firefox funciona con menos aislamiento. El paquete .deb de Nautaz no tiene ese límite.",
        "On this system Firefox runs with less isolation. The Nautaz .deb package does not have that limit.";
    LightOnly: "Esta copia de Nautaz trae Chromium dentro y no admite otros motores. Para Linux, el paquete .deb y nautaz-base sí.",
        "This copy of Nautaz has Chromium inside and takes no other engines. On Linux, the .deb package and nautaz-base do.";
    StatusIncluded: "Incluido en esta instalación. No se puede borrar por separado.",
        "Included in this installation. It cannot be removed separately.";
    StatusNotInstalled: "No instalado", "Not installed";
    StatusReady: "Instalado", "Installed";
    StatusMismatch: "Es de otra versión de Nautaz. Instala el paquete de esta versión.",
        "It is for another version of Nautaz. Install the package for this version.";
    StatusIncomplete: "Está dañado. Instala otra vez su paquete.",
        "It is damaged. Install its package again.";
    StatusUnsupported: "No funciona en este sistema.", "It does not run on this system.";
    PlatformUnsupported: "Todavía no hay motores por separado para este sistema.",
        "There are no separate engines for this system yet.";
    UsedHere: "En uso por esta ventana", "In use by this window";
    UsedElsewhere: "En uso por otro Nautaz", "In use by another Nautaz";
    UsedSpace: "En uso por un espacio", "In use by a space";
    Version: "Versión", "Version";
    Build: "Compilación", "Build";
    Size: "Tamaño", "Size";
    Modes: "Modos", "Modes";
    ModeHeadless: "pruebas y servidor", "tests and server";
    ModeDesktop: "ventana", "window";
    Previous: "Versión anterior disponible: {n}", "Previous version available: {n}";
    Folder: "Carpeta de motores: {n}", "Engines folder: {n}";
    Loading: "Leyendo los motores instalados…", "Reading the installed engines…";

    // Actions.
    Install: "Instalar {engine}", "Install {engine}";
    InstallOther: "Instalar otro paquete…", "Install another package…";
    Verify: "Comprobar archivos", "Check files";
    Rollback: "Volver a la anterior", "Go back to the previous one";
    Remove: "Borrar…", "Remove…";
    RemovePrevious: "Borrar la anterior…", "Remove the previous one…";
    Cancel: "Cancelar", "Cancel";
    Close: "Cerrar", "Close";
    WhyBusy: "Espera a que termine la operación en curso.", "Wait for the current operation to finish.";
    WhyUsedHere: "Lo usa esta ventana. Para borrarlo, cierra Nautaz y ejecuta «nautaz engines remove chromium» en un terminal.",
        "This window is using it. To remove it, close Nautaz and run “nautaz engines remove chromium” in a terminal.";
    WhyUsedElsewhere: "Lo usa otro Nautaz. Ciérralo y vuelve a intentarlo.",
        "Another Nautaz is using it. Close it and try again.";
    WhyUsedSpace: "Lo usa un espacio abierto. Ciérralo y vuelve a intentarlo.",
        "An open space is using it. Close it and try again.";
    WhyNotInstalled: "Primero instala el motor.", "Install the engine first.";
    WhyNotReady: "El motor instalado no se puede usar.", "The installed engine cannot be used.";
    RemoveConfirm: "¿Borrar Chromium? Se conservan los perfiles y los ajustes. Nautaz no podrá abrir páginas hasta que instales un motor.",
        "Remove Chromium? Profiles and settings are kept. Nautaz cannot open pages until you install an engine.";
    RemoveFirefoxConfirm: "¿Borrar Firefox? Los demás motores y los ajustes se conservan.",
        "Remove Firefox? The other engines and the settings are kept.";
    RemovePreviousConfirm: "¿Borrar la compilación {n}? No podrás volver a ella sin su paquete.",
        "Remove build {n}? You cannot go back to it without its package.";
    RemoveNow: "Borrar {engine}", "Remove {engine}";
    RemovePreviousNow: "Borrar la anterior", "Remove the previous one";

    // Install form and preview.
    FormTitle: "Instalar un motor desde un paquete", "Install an engine from a package";
    FormHint: "Descarga los archivos del paquete en una misma carpeta. Nautaz no usa la red para instalarlos.",
        "Download the package files into one folder. Nautaz does not use the network to install them.";
    Descriptor: "Descriptor firmado (.signed.json)", "Signed descriptor (.signed.json)";
    PublicKey: "Clave pública de quien lo firmó (opcional)", "Public key of whoever signed it (optional)";
    KeyHint: "Sin ella solo se acepta un paquete publicado por Nautaz. Usa solo una clave de una fuente de confianza; Nautaz no la recuerda.",
        "Without it only a package published by Nautaz is accepted. Only use a key from a source you trust; Nautaz does not remember it.";
    Browse: "Buscar…", "Browse…";
    NoChooser: "No hay selector de archivos en este sistema: escribe la ruta.",
        "There is no file chooser on this system: type the path.";
    ChooserFailed: "No se pudo usar ese archivo. Elige uno de este equipo o escribe la ruta.",
        "That file could not be used. Choose one on this computer or type the path.";
    ChooserDescriptor: "Elegir el descriptor firmado", "Choose the signed descriptor";
    ChooserKey: "Elegir la clave pública", "Choose the public key";
    ChooserAccept: "Elegir", "Choose";
    ChooserFiles: "Archivos JSON", "JSON files";
    ChooserAll: "Todos los archivos", "All files";
    Review: "Revisar paquete", "Review package";
    WhyFields: "Elige el descriptor.", "Choose the descriptor.";
    PreviewTitle: "Se va a instalar", "What will be installed";
    PartRuntime: "Navegador {engine}", "{engine} browser";
    PartAdapter: "Adaptador de Nautaz", "Nautaz adapter";
    PartReused: "ya instalado, se reutiliza", "already installed, reused";
    PartNew: "{n} en disco", "{n} on disk";
    Needed: "Espacio necesario", "Space needed";
    Free: "Espacio libre", "Free space";
    FreeUnknown: "desconocido", "unknown";
    SignedBy: "Firmado con la clave", "Signed with key";
    Same: "Es la compilación que ya está activa. Se comprobará y se repondrá lo que falte.",
        "This build is already active. It will be checked and anything missing restored.";
    Replaces: "La compilación activa se conserva como versión anterior.",
        "The active build is kept as the previous version.";
    NoSpace: "No hay espacio suficiente en el disco.", "There is not enough space on the disk.";
    // Spec 059: the package published with this version.
    InstallFile: "Instalar desde un archivo…", "Install from a file…";
    PublishedTitle: "Instalar {engine}", "Install {engine}";
    PublishedFirefoxHint: "Nautaz descarga Firefox del servidor de Mozilla y su adaptador de la página de Nautaz, y comprueba los dos con su firma.",
        "Nautaz downloads Firefox from Mozilla's server and its adapter from the Nautaz page, and checks both against its signature.";
    Origin: "Origen", "Origin";
    License: "Licencia", "License";
    PublishedHint: "Nautaz descarga de su página el Chromium preparado para esta versión y comprueba su firma.",
        "Nautaz downloads the Chromium prepared for this version from its page and checks its signature.";
    Download: "Descarga", "Download";
    DownloadNow: "Descargar e instalar", "Download and install";
    CancelDownload: "Cancelar la descarga", "Cancel the download";
    PhaseFinding: "Buscando el {engine} de esta versión…", "Looking for the {engine} of this version…";
    PhaseDownloading: "Descargando {engine}…", "Downloading {engine}…";
    FailOffline: "No hay conexión con el servidor de la descarga.", "The download server cannot be reached.";
    FailNotPublished: "Todavía no hay un {engine} publicado para esta versión. Puedes instalarlo desde un archivo.",
        "There is no {engine} published for this version yet. You can install it from a file.";
    FailCancelled: "Descarga cancelada. No se ha instalado nada.", "Download cancelled. Nothing was installed.";
    InstallNow: "Instalar {engine}", "Install {engine}";

    // Work.
    PhaseReviewing: "Comprobando la firma del paquete…", "Checking the package signature…";
    PhaseWaiting: "Esperando a que termine otra operación con los motores…",
        "Waiting for another engine operation to finish…";
    PhaseVerifying: "Comprobando los archivos…", "Checking the files…";
    PhaseExtracting: "Extrayendo…", "Extracting…";
    PhaseTesting: "Probando el motor con una página local…", "Testing the engine with a local page…";
    PhaseActivating: "Activando…", "Activating…";
    PhaseCleaning: "Terminando…", "Finishing…";
    PhaseRemoving: "Borrando…", "Removing…";
    PhaseSaving: "Guardando…", "Saving…";
    WorkHint: "Puedes cerrar los ajustes: el trabajo continúa.",
        "You can close the settings: the work goes on.";
    DoneInstalled: "{engine} instalado y probado.", "{engine} installed and tested.";
    DoneChooseIt: "Puedes elegirlo abajo para las pruebas o pedirlo al abrir un espacio.",
        "You can choose it below for tests or ask for it when opening a space.";
    DoneAlready: "{engine} ya estaba instalado y sus archivos están bien.",
        "{engine} was already installed and its files are fine.";
    DoneVerified: "Los archivos coinciden con los del paquete firmado.",
        "The files match those of the signed package.";
    DoneRolledBack: "La versión anterior está activa otra vez.", "The previous version is active again.";
    DoneRemoved: "{engine} borrado. Se han liberado {n}.", "{engine} removed. {n} freed.";
    DoneRemovedPrevious: "Versión anterior borrada. Se han liberado {n}.",
        "Previous version removed. {n} freed.";
    DoneDefault: "Motor por defecto guardado.", "Default engine saved.";

    // Defaults.
    Defaults: "Motor por defecto", "Default engine";
    DefaultHeadless: "Para pruebas y servidor", "For tests and server";
    DefaultHeadlessHint: "El que usan «nautaz serve» y las pruebas sin ventana.",
        "Used by “nautaz serve” and by tests without a window.";
    DefaultDesktop: "Para la ventana", "For the window";
    DefaultDesktopHint: "El que usa esta ventana al abrirse.", "Used by this window when it opens.";
    Automatic: "Automático", "Automatic";
    AutomaticHint: "Automático usa el recomendado, si está instalado.",
        "Automatic uses the recommended one, if it is installed.";

    // Restart.
    RestartTitle: "Reinicia Nautaz para usar Chromium", "Restart Nautaz to use Chromium";
    RestartSwitchTitle: "Reinicia Nautaz para cambiar de versión", "Restart Nautaz to change version";
    RestartBody: "Un motor solo se carga al arrancar. Se conservan los ajustes y las conexiones de tus agentes, que volverán a conectarse solos.",
        "An engine only loads at startup. Settings and your agents' connections are kept, and they reconnect by themselves.";
    RestartPaused: "Los agentes en pausa o revocados seguirán así después del reinicio, también en sesiones nuevas, hasta que los reanudes en Ajustes › Agentes.",
        "Paused and revoked agents stay so after the restart, new sessions included, until you resume them in Settings › Agents.";
    RestartPausedUnsaved: "No se han podido guardar las pausas y revocaciones de agentes: después del reinicio volverán a tener acceso.",
        "The paused and revoked agents could not be saved: after the restart they have access again.";
    RestartSpaces: "Se cerrarán los espacios abiertos: {n}.", "Open spaces will be closed: {n}.";
    Restart: "Reiniciar Nautaz", "Restart Nautaz";
    Restarting: "Reiniciando…", "Restarting…";

    // Failures.
    FailInUse: "Otro Nautaz está usando este motor. Ciérralo y vuelve a intentarlo.",
        "Another Nautaz is using this engine. Close it and try again.";
    FailInUseHere: "Esta ventana está usando este motor. Cierra Nautaz y hazlo con «nautaz engines» en un terminal.",
        "This window is using this engine. Close Nautaz and do it with “nautaz engines” in a terminal.";
    FailSignature: "La firma no es válida con esa clave. No se ha instalado nada. Comprueba que el paquete y la clave son de la misma fuente.",
        "The signature is not valid with that key. Nothing was installed. Check that the package and the key come from the same source.";
    FailKey: "Ese archivo no es una clave pública de Nautaz.", "That file is not a Nautaz public key.";
    FailHash: "Un archivo del paquete no es el que se firmó. Descárgalo otra vez.",
        "A file of the package is not the one that was signed. Download it again.";
    FailPackage: "No se puede leer el paquete. Comprueba que todos sus archivos están en la misma carpeta que el descriptor.",
        "The package cannot be read. Check that all its files are in the same folder as the descriptor.";
    FailDisk: "No hay espacio suficiente. Libera espacio y repite.",
        "There is not enough space. Free some and try again.";
    FailHealth: "El motor no pasó la prueba y no se ha activado.",
        "The engine failed its test and was not activated.";
    FailDependency: "Falta una biblioteca del sistema que el motor necesita.",
        "A system library the engine needs is missing.";
    FailSandbox: "Este sistema no deja que esta copia de Nautaz aísle las páginas de Chromium, y sin ese aislamiento no se abre. En Ubuntu 24.04 o posterior, instala Nautaz con su paquete .deb.",
        "This system does not let this copy of Nautaz isolate the pages of Chromium, and it does not open without that. On Ubuntu 24.04 or later, install Nautaz with its .deb package.";
    FailVersion: "El paquete es de otra versión de Nautaz.", "The package is for another version of Nautaz.";
    FailPlatform: "El paquete es para otro sistema.", "The package is for another system.";
    FailPreferences: "No se pueden leer los motores por defecto. Elige uno abajo para corregirlo; se guarda una copia del archivo.",
        "The default engines cannot be read. Choose one below to fix it; a copy of the file is kept.";
    FailIncomplete: "Los archivos instalados han cambiado o faltan. Instala otra vez el paquete.",
        "The installed files changed or are missing. Install the package again.";
    FailExpired: "Revisa el paquete otra vez antes de instalarlo.", "Review the package again before installing it.";
    FailRestart: "Nautaz no se puede reiniciar desde aquí. Ciérralo y ábrelo otra vez.",
        "Nautaz cannot restart from here. Close it and open it again.";
    FailOther: "No se pudo completar. No ha cambiado el motor activo.",
        "It could not be completed. The active engine did not change.";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m15_both_languages_have_text_and_the_same_placeholders() {
        for key in EngKey::ALL {
            let [es, en] = [Locale::Es, Locale::En].map(|locale| tr_eng(locale, *key));
            assert!(!es.trim().is_empty() && !en.trim().is_empty(), "{key:?}");
            assert_eq!(es.contains("{n}"), en.contains("{n}"), "{key:?}");
            assert_eq!(es.contains("{engine}"), en.contains("{engine}"), "{key:?}");
        }
    }
}
