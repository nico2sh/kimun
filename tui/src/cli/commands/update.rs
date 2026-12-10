//! `kimun update [--check]` — check for a newer release and, where the install
//! channel permits, self-update in place.

use color_eyre::eyre::Result;

use crate::logic::update::{self as rules, Frontend, UpdateOffer};
use crate::update;

/// Run the update command. `check_only` reports without downloading.
pub async fn run(check_only: bool) -> Result<()> {
    let config_dir = crate::settings::config_dir()?;

    // One GitHub round-trip: fetch the release once, derive the status from it,
    // and (if applying) reuse the very same release — no second fetch.
    let latest = update::latest_release().await?;
    let status = update::status_for(&config_dir, &latest);

    println!("Current version: {}", status.current);
    println!("Latest version:  {}", status.latest);

    if !status.update_available {
        println!("kimün is up to date.");
        return Ok(());
    }

    println!("Update available: {} → {}", status.current, status.latest);

    match next_step(
        check_only,
        rules::offer(status.channel, Frontend::Terminal.binary_published()),
    ) {
        Next::Install => {}
        Next::Stop(message) => {
            if let Some(message) = message {
                println!("{message}");
            }
            return Ok(());
        }
    }

    println!("Downloading and installing {}...", status.latest);
    update::install(latest, update::Product::Terminal).await?;
    println!(
        "Updated to {}. Restart kimün to use the new version.",
        status.latest
    );
    Ok(())
}

/// What `kimun update` does once it knows that a newer release exists.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// Download and install the release.
    Install,
    /// Stop, after printing the message if there is one.
    Stop(Option<String>),
}

/// The step after "Update available" for `offer`. With `check_only` nothing
/// installs, but the `desktop` channel still says that the desktop app
/// updates this terminal app.
fn next_step(check_only: bool, offer: UpdateOffer) -> Next {
    match offer {
        UpdateOffer::WithDesktopApp => Next::Stop(Some(rules::WITH_DESKTOP_APP_TEXT.to_string())),
        _ if check_only => Next::Stop(None),
        UpdateOffer::Install => Next::Install,
        UpdateOffer::PackageManager { command: Some(cmd) } => {
            Next::Stop(Some(format!("To upgrade, run: {cmd}")))
        }
        UpdateOffer::PackageManager { command: None } | UpdateOffer::Download => {
            Next::Stop(Some(format!(
                "This install cannot self-update. Download the latest release from {}",
                update::releases_url()
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_on_the_desktop_channel_says_to_update_the_desktop_app() {
        assert_eq!(
            next_step(true, UpdateOffer::WithDesktopApp),
            Next::Stop(Some(rules::WITH_DESKTOP_APP_TEXT.to_string()))
        );
    }

    #[test]
    fn check_on_other_channels_prints_nothing_more() {
        assert_eq!(next_step(true, UpdateOffer::Install), Next::Stop(None));
        assert_eq!(
            next_step(
                true,
                UpdateOffer::PackageManager {
                    command: Some("brew upgrade kimun")
                }
            ),
            Next::Stop(None)
        );
        assert_eq!(next_step(true, UpdateOffer::Download), Next::Stop(None));
    }

    #[test]
    fn without_check_the_offer_decides() {
        assert_eq!(next_step(false, UpdateOffer::Install), Next::Install);
        assert_eq!(
            next_step(false, UpdateOffer::WithDesktopApp),
            Next::Stop(Some(rules::WITH_DESKTOP_APP_TEXT.to_string()))
        );
        assert_eq!(
            next_step(
                false,
                UpdateOffer::PackageManager {
                    command: Some("brew upgrade kimun")
                }
            ),
            Next::Stop(Some("To upgrade, run: brew upgrade kimun".into()))
        );
    }
}
