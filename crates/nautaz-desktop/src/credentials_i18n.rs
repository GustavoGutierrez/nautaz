//! Spec 052 (C03, C13): strings of the «Credenciales» settings section, the panel's
//! «Sesión: <name>» chip, the space menu's credentials toggle and the sign-in activity
//! rows. Same rule as `i18n::Key`: an exhaustive `match` per locale, so a missing
//! translation does not compile.

use crate::i18n::Locale;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CredKey {
    Intro,
    TestOnly,
    Add,
    Empty,
    Loading,
    Unavailable,
    FilePath,
    Totp,
    Recipe,
    Yes,
    No,
    Edit,
    Delete,
    DeleteConfirm,
    AddTitle,
    EditTitle,
    Name,
    NameRule,
    Origins,
    OriginsHint,
    Username,
    Password,
    PasswordHint,
    PasswordKeep,
    TotpSecret,
    TotpHint,
    TotpKeep,
    RemoveTotp,
    Note,
    NoteHint,
    RecipeKept,
    RecipeNone,
    Save,
    Saving,
    Saved,
    Deleted,
    ErrNameInvalid,
    ErrNameTaken,
    ErrOriginsMissing,
    ErrOriginInvalid,
    ErrUsernameMissing,
    ErrPasswordMissing,
    ErrPasswordInvalid,
    ErrTotpInvalid,
    ChipVerified,
    ChipUnverified,
    ChipTooltip,
    TooltipOrigin,
    TooltipVerified,
    TooltipUnverified,
    MenuAllow,
    MenuDeny,
    MenuAllowed,
    MenuHint,
    ActivityVerified,
    ActivityNotVerified,
}

impl CredKey {
    pub const ALL: [CredKey; 56] = [
        CredKey::Intro,
        CredKey::TestOnly,
        CredKey::Add,
        CredKey::Empty,
        CredKey::Loading,
        CredKey::Unavailable,
        CredKey::FilePath,
        CredKey::Totp,
        CredKey::Recipe,
        CredKey::Yes,
        CredKey::No,
        CredKey::Edit,
        CredKey::Delete,
        CredKey::DeleteConfirm,
        CredKey::AddTitle,
        CredKey::EditTitle,
        CredKey::Name,
        CredKey::NameRule,
        CredKey::Origins,
        CredKey::OriginsHint,
        CredKey::Username,
        CredKey::Password,
        CredKey::PasswordHint,
        CredKey::PasswordKeep,
        CredKey::TotpSecret,
        CredKey::TotpHint,
        CredKey::TotpKeep,
        CredKey::RemoveTotp,
        CredKey::Note,
        CredKey::NoteHint,
        CredKey::RecipeKept,
        CredKey::RecipeNone,
        CredKey::Save,
        CredKey::Saving,
        CredKey::Saved,
        CredKey::Deleted,
        CredKey::ErrNameInvalid,
        CredKey::ErrNameTaken,
        CredKey::ErrOriginsMissing,
        CredKey::ErrOriginInvalid,
        CredKey::ErrUsernameMissing,
        CredKey::ErrPasswordMissing,
        CredKey::ErrPasswordInvalid,
        CredKey::ErrTotpInvalid,
        CredKey::ChipVerified,
        CredKey::ChipUnverified,
        CredKey::ChipTooltip,
        CredKey::TooltipOrigin,
        CredKey::TooltipVerified,
        CredKey::TooltipUnverified,
        CredKey::MenuAllow,
        CredKey::MenuDeny,
        CredKey::MenuAllowed,
        CredKey::MenuHint,
        CredKey::ActivityVerified,
        CredKey::ActivityNotVerified,
    ];
}

pub fn tr_cred(locale: Locale, key: CredKey) -> &'static str {
    match locale {
        Locale::Es => es(key),
        Locale::En => en(key),
    }
}

/// Translation with `{n}` substituted.
pub fn tr_cred_n(locale: Locale, key: CredKey, n: impl std::fmt::Display) -> String {
    tr_cred(locale, key).replace("{n}", &n.to_string())
}

fn es(key: CredKey) -> &'static str {
    match key {
        CredKey::Intro => {
            "Cuentas con las que un agente puede iniciar sesión por nombre (login) sin ver nunca los valores. Solo tú las gestionas, aquí o con nautaz credentials; el archivo va cifrado con la clave de tu llavero."
        }
        CredKey::TestOnly => {
            "Guarda solo cuentas de prueba o de staging, nunca tus cuentas personales."
        }
        CredKey::Add => "Añadir credencial",
        CredKey::Empty => "Aún no hay credenciales.",
        CredKey::Loading => "Cargando…",
        CredKey::Unavailable => "No se puede abrir la bóveda de credenciales. Motivo:",
        CredKey::FilePath => "Archivo: {n}",
        CredKey::Totp => "TOTP",
        CredKey::Recipe => "Receta",
        CredKey::Yes => "sí",
        CredKey::No => "no",
        CredKey::Edit => "Editar",
        CredKey::Delete => "Eliminar",
        CredKey::DeleteConfirm => {
            "¿Eliminar «{n}»? Ningún agente podrá volver a iniciar sesión con ella. No se puede deshacer."
        }
        CredKey::AddTitle => "Nueva credencial",
        CredKey::EditTitle => "Editar «{n}»",
        CredKey::Name => "Nombre",
        CredKey::NameRule => {
            "Minúsculas, números y guiones, hasta 64 caracteres. Es el nombre que pide el agente."
        }
        CredKey::Origins => "Orígenes",
        CredKey::OriginsHint => {
            "Uno por línea: https://staging.example.com, http://localhost:4200 o https://*.example.com. Solo se rellena en estas páginas."
        }
        CredKey::Username => "Usuario",
        CredKey::Password => "Contraseña",
        CredKey::PasswordHint => "Nunca se muestra ni llega al agente. Entre 4 y 4096 bytes.",
        CredKey::PasswordKeep => "Sin cambios: escribe una nueva para reemplazarla",
        CredKey::TotpSecret => "Secreto TOTP (opcional)",
        CredKey::TotpHint => {
            "En base32, como lo muestra la app de autenticación. Nautaz calcula el código del momento (6 dígitos, 30 s)."
        }
        CredKey::TotpKeep => "Hay un secreto guardado: escribe otro para reemplazarlo",
        CredKey::RemoveTotp => "Quitar el TOTP",
        CredKey::Note => "Nota (opcional)",
        CredKey::NoteHint => "Solo la ves tú; nunca llega al agente.",
        CredKey::RecipeKept => {
            "Tiene una receta de inicio de sesión y se conserva. Para cambiarla: nautaz credentials edit <nombre> --recipe-file receta.json"
        }
        CredKey::RecipeNone => {
            "Sin receta: Nautaz detecta el formulario. Para pasos propios: nautaz credentials edit <nombre> --recipe-file receta.json"
        }
        CredKey::Save => "Guardar",
        CredKey::Saving => "Guardando…",
        CredKey::Saved => "Credencial «{n}» guardada.",
        CredKey::Deleted => "Credencial «{n}» eliminada.",
        CredKey::ErrNameInvalid => {
            "El nombre solo admite minúsculas, números y guiones (hasta 64 caracteres)."
        }
        CredKey::ErrNameTaken => "Ya hay una credencial con ese nombre.",
        CredKey::ErrOriginsMissing => "Añade al menos un origen.",
        CredKey::ErrOriginInvalid => {
            "Origen no válido: {n}. Usa http:// o https:// con un host, sin ruta; el comodín solo como *.dominio."
        }
        CredKey::ErrUsernameMissing => "Escribe el usuario.",
        CredKey::ErrPasswordMissing => "Escribe la contraseña.",
        CredKey::ErrPasswordInvalid => {
            "La contraseña debe tener entre 4 y 4096 bytes, sin caracteres de control."
        }
        CredKey::ErrTotpInvalid => {
            "El secreto TOTP no es base32 válido o es demasiado corto (mínimo 10 bytes)."
        }
        CredKey::ChipVerified => "Sesión: {n}",
        CredKey::ChipUnverified => "Sin verificar: {n}",
        CredKey::ChipTooltip => "Inicio de sesión con la credencial guardada «{n}»",
        CredKey::TooltipOrigin => "Origen: {n}",
        CredKey::TooltipVerified => "Verificado: se cumplió la condición de éxito",
        CredKey::TooltipUnverified => "Sin verificar: la condición de éxito no se cumplió",
        CredKey::MenuAllow => "Permitir iniciar sesión con credenciales",
        CredKey::MenuDeny => "Dejar de permitir credenciales",
        CredKey::MenuAllowed => "Credenciales guardadas permitidas en este espacio",
        CredKey::MenuHint => {
            "Deja que un agente inicie sesión aquí con login y tus credenciales guardadas, solo en sus orígenes. Apagado por defecto."
        }
        CredKey::ActivityVerified => "verificado",
        CredKey::ActivityNotVerified => "sin verificar",
    }
}

fn en(key: CredKey) -> &'static str {
    match key {
        CredKey::Intro => {
            "Accounts an agent can sign in with by name (login) without ever seeing the values. Only you manage them, here or with nautaz credentials; the file is encrypted with your keyring key."
        }
        CredKey::TestOnly => "Store test or staging accounts only, never your personal accounts.",
        CredKey::Add => "Add credential",
        CredKey::Empty => "No credentials yet.",
        CredKey::Loading => "Loading…",
        CredKey::Unavailable => "The credential vault cannot be opened. Reason:",
        CredKey::FilePath => "File: {n}",
        CredKey::Totp => "TOTP",
        CredKey::Recipe => "Recipe",
        CredKey::Yes => "yes",
        CredKey::No => "no",
        CredKey::Edit => "Edit",
        CredKey::Delete => "Delete",
        CredKey::DeleteConfirm => {
            "Delete “{n}”? No agent will be able to sign in with it again. This cannot be undone."
        }
        CredKey::AddTitle => "New credential",
        CredKey::EditTitle => "Edit “{n}”",
        CredKey::Name => "Name",
        CredKey::NameRule => {
            "Lowercase letters, digits and dashes, up to 64 characters. It is the name the agent asks for."
        }
        CredKey::Origins => "Origins",
        CredKey::OriginsHint => {
            "One per line: https://staging.example.com, http://localhost:4200 or https://*.example.com. Filled only on these pages."
        }
        CredKey::Username => "Username",
        CredKey::Password => "Password",
        CredKey::PasswordHint => "Never shown and never sent to the agent. 4 to 4096 bytes.",
        CredKey::PasswordKeep => "Unchanged: type a new one to replace it",
        CredKey::TotpSecret => "TOTP secret (optional)",
        CredKey::TotpHint => {
            "Base32, as the authenticator app shows it. Nautaz computes the current code (6 digits, 30 s)."
        }
        CredKey::TotpKeep => "A secret is stored: type another to replace it",
        CredKey::RemoveTotp => "Remove the TOTP",
        CredKey::Note => "Note (optional)",
        CredKey::NoteHint => "Only you see it; it never reaches the agent.",
        CredKey::RecipeKept => {
            "It has a sign-in recipe, which is kept. To change it: nautaz credentials edit <name> --recipe-file recipe.json"
        }
        CredKey::RecipeNone => {
            "No recipe: Nautaz detects the form. For custom steps: nautaz credentials edit <name> --recipe-file recipe.json"
        }
        CredKey::Save => "Save",
        CredKey::Saving => "Saving…",
        CredKey::Saved => "Credential “{n}” saved.",
        CredKey::Deleted => "Credential “{n}” deleted.",
        CredKey::ErrNameInvalid => {
            "The name takes only lowercase letters, digits and dashes (up to 64 characters)."
        }
        CredKey::ErrNameTaken => "There is already a credential with that name.",
        CredKey::ErrOriginsMissing => "Add at least one origin.",
        CredKey::ErrOriginInvalid => {
            "Invalid origin: {n}. Use http:// or https:// with a host and no path; a wildcard only as *.domain."
        }
        CredKey::ErrUsernameMissing => "Type the username.",
        CredKey::ErrPasswordMissing => "Type the password.",
        CredKey::ErrPasswordInvalid => {
            "The password must be 4 to 4096 bytes without control characters."
        }
        CredKey::ErrTotpInvalid => {
            "The TOTP secret is not valid base32 or is too short (10 bytes at least)."
        }
        CredKey::ChipVerified => "Session: {n}",
        CredKey::ChipUnverified => "Unverified: {n}",
        CredKey::ChipTooltip => "Signed in with the saved credential “{n}”",
        CredKey::TooltipOrigin => "Origin: {n}",
        CredKey::TooltipVerified => "Verified: the success condition held",
        CredKey::TooltipUnverified => "Unverified: the success condition did not hold",
        CredKey::MenuAllow => "Allow signing in with credentials",
        CredKey::MenuDeny => "Stop allowing credentials",
        CredKey::MenuAllowed => "Saved credentials allowed in this space",
        CredKey::MenuHint => {
            "Lets an agent sign in here with login and your saved credentials, only on their origins. Off by default."
        }
        CredKey::ActivityVerified => "verified",
        CredKey::ActivityNotVerified => "unverified",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec052_every_credentials_key_is_translated_with_the_same_placeholders() {
        for key in CredKey::ALL {
            for locale in Locale::ALL {
                assert!(
                    !tr_cred(locale, key).trim().is_empty(),
                    "{key:?} {locale:?}"
                );
            }
            assert_eq!(
                tr_cred(Locale::Es, key).contains("{n}"),
                tr_cred(Locale::En, key).contains("{n}"),
                "{key:?}"
            );
        }
    }
}
