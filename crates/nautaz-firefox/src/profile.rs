//! The throwaway profile of a space and the command line of Firefox. Only our own profile is
//! written: the files of Firefox stay as Mozilla published them.

/// Preferences as they are written: no updates, no telemetry, no first-run pages, nothing asked
/// from the network that the page did not ask for. That includes the lists of Safe Browsing and
/// of revoked certificates, so neither protects here: a space of Firefox is for tests, and it
/// gets no sensitive data. The sandbox and the checks of every certificate keep their default.
const PREFERENCES: &[(&str, &str)] = &[
    ("app.normandy.enabled", "false"),
    ("app.shield.optoutstudies.enabled", "false"),
    ("app.update.auto", "false"),
    ("app.update.background.enabled", "false"),
    ("app.update.checkInstallTime", "false"),
    ("app.update.disabledForTesting", "true"),
    ("browser.aboutwelcome.enabled", "false"),
    ("browser.contentblocking.report.lockwise.enabled", "false"),
    ("browser.discovery.enabled", "false"),
    ("browser.ml.enable", "false"),
    ("browser.newtabpage.enabled", "false"),
    (
        "browser.newtabpage.activity-stream.feeds.system.topstories",
        "false",
    ),
    ("browser.region.network.url", "\"\""),
    ("browser.region.update.enabled", "false"),
    ("browser.safebrowsing.blockedURIs.enabled", "false"),
    ("browser.safebrowsing.downloads.enabled", "false"),
    ("browser.safebrowsing.malware.enabled", "false"),
    ("browser.safebrowsing.phishing.enabled", "false"),
    ("browser.safebrowsing.update.enabled", "false"),
    ("browser.search.update", "false"),
    ("browser.sessionhistory.max_total_viewers", "0"),
    ("browser.sessionstore.resume_from_crash", "false"),
    ("browser.shell.checkDefaultBrowser", "false"),
    ("browser.startup.homepage", r#""about:blank""#),
    ("browser.startup.homepage_override.mstone", r#""ignore""#),
    ("browser.startup.page", "0"),
    ("browser.topsites.contile.enabled", "false"),
    ("browser.urlbar.quicksuggest.enabled", "false"),
    ("datareporting.healthreport.uploadEnabled", "false"),
    ("datareporting.policy.dataSubmissionEnabled", "false"),
    ("datareporting.usage.uploadEnabled", "false"),
    ("dom.ipc.processPrelaunch.enabled", "false"),
    ("dom.push.connection.enabled", "false"),
    ("dom.push.serverURL", "\"\""),
    ("extensions.getAddons.cache.enabled", "false"),
    ("extensions.getAddons.discovery.api_url", r#""data:,""#),
    ("extensions.systemAddon.update.enabled", "false"),
    ("extensions.update.enabled", "false"),
    ("fission.bfcacheInParent", "false"),
    ("geo.provider.network.url", "\"\""),
    ("media.gmp-manager.updateEnabled", "false"),
    ("media.gmp-manager.url", r#""data:,""#),
    ("messaging-system.rsexperimentloader.enabled", "false"),
    ("nimbus.rollouts.enabled", "false"),
    ("network.captive-portal-service.enabled", "false"),
    ("network.connectivity-service.enabled", "false"),
    ("network.dns.disablePrefetch", "true"),
    ("network.http.speculative-parallel-limit", "0"),
    ("network.prefetch-next", "false"),
    ("network.predictor.enabled", "false"),
    ("security.remote_settings.crlite_filters.enabled", "false"),
    ("security.remote_settings.intermediates.enabled", "false"),
    (
        "services.settings.server",
        r#""data:,#remote-settings-dummy/v1""#,
    ),
    ("signon.rememberSignons", "false"),
    ("startup.homepage_welcome_url", "\"\""),
    ("toolkit.telemetry.enabled", "false"),
    ("toolkit.telemetry.server", r#""data:,""#),
    ("toolkit.telemetry.unified", "false"),
    ("trailhead.firstrun.didSeeAboutWelcome", "true"),
];

/// The `user.js` of the profile.
pub fn user_js() -> String {
    PREFERENCES
        .iter()
        .map(|(name, value)| format!("user_pref(\"{name}\", {value});\n"))
        .collect()
}

/// Of the environment of the executor, what Firefox gets.
pub const INHERITED: [&str; 3] = ["PATH", "LANG", "LC_ALL"];

/// And what is added, besides its folders. The release build only honours the dummy settings
/// server of [`PREFERENCES`] with the second one: without it Firefox calls Mozilla at start.
pub const ENVIRONMENT: [(&str, &str); 2] = [
    ("MOZ_CRASHREPORTER_DISABLE", "1"),
    ("MOZ_REMOTE_SETTINGS_DEVTOOLS", "1"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m16_the_profile_is_quiet_and_keeps_the_defenses() {
        let file = user_js();
        for line in [
            "user_pref(\"app.update.auto\", false);\n",
            "user_pref(\"browser.startup.homepage\", \"about:blank\");\n",
            "user_pref(\"browser.sessionhistory.max_total_viewers\", 0);\n",
            "user_pref(\"services.settings.server\", \"data:,#remote-settings-dummy/v1\");\n",
        ] {
            assert!(file.contains(line), "{line}");
        }
        assert_eq!(file.lines().count(), PREFERENCES.len());
        assert!(!file.contains("sandbox"));
        assert!(
            ENVIRONMENT
                .iter()
                .all(|(name, _)| !name.contains("SANDBOX"))
        );
    }
}
