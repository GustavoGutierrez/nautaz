//! Spec 059: strings of the update card and Settings › «Actualizaciones». One table with both
//! languages per key: a key without one of them does not compile.

use crate::engines_i18n::strings;
use crate::i18n::Locale;

/// [`tr_up`] with `{n}` replaced.
pub fn tr_up_n(locale: Locale, key: UpKey, n: impl std::fmt::Display) -> String {
    tr_up(locale, key).replace("{n}", &n.to_string())
}

strings! {
    UpKey, tr_up;

    Intro: "Nautaz avisa cuando hay una versión nueva. Nunca se instala sin que lo apruebes.",
        "Nautaz tells you when there is a new version. It is never installed without your approval.";
    AutoCheck: "Buscar actualizaciones automáticamente", "Check for updates automatically";
    AutoCheckHint: "Al abrir y una vez al día. Consulta nautaz.dev, sin enviar datos tuyos ni tu versión.",
        "When it opens and once a day. It asks nautaz.dev, without sending your data or your version.";
    OffEnvironment: "Desactivado en este equipo con NAUTAZ_NO_UPDATE_CHECK o CI.",
        "Turned off on this computer with NAUTAZ_NO_UPDATE_CHECK or CI.";
    OffDevelopment: "Esta compilación de desarrollo no busca sola.",
        "This development build does not check by itself.";
    CheckNow: "Buscar actualizaciones", "Check for updates";
    Checking: "Buscando actualizaciones…", "Checking for updates…";
    UpToDate: "Tienes la última versión ({n}).", "You have the latest version ({n}).";
    Installed: "Versión instalada: {n}", "Installed version: {n}";

    // From the Debian package that had Chromium inside.
    LostChromium: "El paquete .deb ya no trae Chromium dentro: se instala aparte en «Motores web» y se actualiza con Nautaz. Tus ajustes y perfiles se conservan.",
        "The .deb package no longer has Chromium inside: it is installed apart in “Web engines” and updated with Nautaz. Your settings and profiles are kept.";

    TitleAvailable: "Hay una versión nueva de Nautaz", "There is a new version of Nautaz";
    TitleInstalling: "Actualizando Nautaz", "Updating Nautaz";
    TitleReady: "Nautaz se ha actualizado", "Nautaz has been updated";
    TitleFailed: "No se pudo actualizar Nautaz", "Nautaz could not be updated";
    Download: "Descarga {n}.", "It downloads {n}.";
    WithEngine: "Incluye el {n} de la versión nueva.",
        "It includes the {n} of the new version.";
    WithAdapter: "Incluye el adaptador de {n}; el navegador ya instalado se reutiliza.",
        "It includes the {n} adapter; the browser already installed is reused.";
    KeepsWorking: "Puedes seguir trabajando mientras se instala.",
        "You can keep working while it installs.";
    AsksPassword: "El sistema te pedirá permiso para cambiar el paquete.",
        "The system will ask you for permission to change the package.";
    ByCommand: "Desde un terminal:", "From a terminal:";
    CopyCommand: "Copiar comando", "Copy command";
    Copied: "Copiado", "Copied";

    Install: "Instalar", "Install";
    WhatsNew: "Novedades", "What's new";
    Later: "Ahora no", "Not now";
    Skip: "Saltar esta versión", "Skip this version";
    OpenPage: "Abrir la página de descargas", "Open the download page";
    Cancel: "Cancelar", "Cancel";
    Cancelling: "Cancelando…", "Cancelling…";
    Retry: "Reintentar", "Try again";
    Restart: "Reiniciar Nautaz", "Restart Nautaz";
    LinkFailed: "No se pudo abrir la página en el navegador: {n}",
        "The page could not be opened in the browser: {n}";

    StepDownloading: "Descargando: {n}", "Downloading: {n}";
    StepVerifying: "Comprobando firma y archivos…", "Checking the signature and the files…";
    StepTesting: "Probando la versión nueva…", "Testing the new version…";
    StepInstalling: "Instalando…", "Installing…";

    ReadyBody: "La versión nueva se usará al reiniciar. Los ajustes y las conexiones de tus agentes se conservan.",
        "The new version is used after a restart. Settings and your agents' connections are kept.";
    ReadySpaces: "Se cerrarán los espacios abiertos: {n}.", "Open spaces will be closed: {n}.";
    ReadyRunning: "Hay un proyecto en ejecución. Podrás reiniciar cuando termine.",
        "A project is running. You can restart when it ends.";
    ReadyEngines: "Reinicia Nautaz para gestionar los motores de la versión nueva.",
        "Restart Nautaz to manage the engines of the new version.";
    WhyEngineWork: "Espera a que termine la operación con los motores.",
        "Wait for the engine operation to finish.";

    ByHand: "Esta copia no se puede actualizar sola. Descarga la versión nueva.",
        "This copy cannot update itself. Download the new version.";
    ByHandUnpacked: "Es un paquete descomprimido que nadie gestiona. Instálalo una vez y se actualizará solo.",
        "This is an unpacked package that nothing manages. Install it once and it will update itself.";
    NeedsRoot: "El paquete es del sistema y aquí no se puede pedir permiso.",
        "The package belongs to the system and permission cannot be asked for here.";
    NoPermission: "Tu usuario no puede escribir donde está instalado Nautaz.",
        "Your user cannot write where Nautaz is installed.";
    AsItsUser: "Nautaz se está ejecutando como root. Actualiza con el usuario que lo instaló.",
        "Nautaz is running as root. Update it as the user who installed it.";
    TooOld: "Esta versión es demasiado antigua para actualizarse sola. Descarga la nueva.",
        "This version is too old to update itself. Download the new one.";

    FailOffline: "No hay conexión con el servidor de actualizaciones.",
        "The update server cannot be reached.";
    FailNotPublished: "Todavía no hay ninguna versión publicada para actualizar.",
        "No version has been published for updates yet.";
    FailSignature: "La firma no es de Nautaz. No se ha instalado nada.",
        "The signature is not from Nautaz. Nothing was installed.";
    FailAnswer: "La respuesta del servidor de actualizaciones no es válida. No se ha instalado nada.",
        "The answer of the update server is not valid. Nothing was installed.";
    FailDamaged: "El archivo descargado no coincide con el firmado. No se ha instalado nada.",
        "The downloaded file does not match the signed one. Nothing was installed.";
    FailOlder: "El servidor ha dado una versión anterior a la que ya se conocía. No se ha instalado nada.",
        "The server gave a version older than one already known. Nothing was installed.";
    FailDisk: "No hay espacio suficiente en el disco.", "There is not enough space on the disk.";
    FailPermission: "No se dio permiso para instalar.", "Permission to install was not given.";
    FailTest: "La versión nueva no pasó la prueba en este equipo. Sigue la que tenías.",
        "The new version did not pass its test on this computer. The one you had is still in use.";
    FailBusy: "Otra actualización está en curso.", "Another update is in progress.";
    FailOther: "Sigue la versión que tenías.", "The version you had is still in use.";
}
