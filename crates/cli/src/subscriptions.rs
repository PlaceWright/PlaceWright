//! `placewright-cli cancel-subscriptions <placewright.toml> [--yes]`: cancels every subscription
//! that was begun in the single-player game, for a developer who closes it or takes its relay
//! down. A hosted game's are cancelled by its server's own `subscriptions cancel-all`.

use std::fmt::Write as _;
use std::path::Path;

use placewright_packager::Project;
use placewright_payments::{env_var, Closer, Internet, Provider, Settings, Use};

use crate::{flags, project, CliError};

const COMMAND: &str = "cancel-subscriptions: ";

/// How many are gone through between two lines that say so.
const SAY_EACH: usize = 20;

/// Runs `cancel-subscriptions`.
pub(crate) fn command(args: &[String]) -> Result<(), CliError> {
    let (mut path, mut is_sure) = (None, false);
    for arg in args {
        match arg.as_str() {
            "--yes" => is_sure = true,
            other => flags::path(COMMAND, &mut path, other)?,
        }
    }
    let path = path.ok_or_else(|| CliError::usage(format!("{COMMAND}give a placewright.toml")))?;
    let mut project = project::read_project(Path::new(path))?;
    project::give_secrets(&mut project);
    let (provider, settings) = paid(&project)?;
    let mut closer = provider
        .closer(settings, Box::new(Internet::default()))
        .ok_or_else(|| {
            CliError::failed(format!(
                "no subscription is sold through {} in a single-player game",
                provider.title()
            ))
        })?;
    close(&mut *closer, provider.title(), project.game_id, is_sure)
}

/// Who takes the payments of the single-player game, with all that they ask for.
fn paid(project: &Project) -> Result<(&'static dyn Provider, &Settings), CliError> {
    let paid = project.purchases.relayed().ok_or_else(|| {
        CliError::failed(
            "the project names nobody in [purchases] who sells through a relay: put back the \
             provider that players paid through",
        )
    })?;
    let provider = paid.provider();
    let missing = paid.missing_fields(&[Use::Alone]);
    let Some(field) = missing.first() else {
        return Ok((provider, &paid.settings));
    };
    Err(CliError::failed(match field.secret {
        true => format!(
            "give the {} as {}: the project file never has it",
            field.label,
            env_var(provider, field)
        ),
        false => format!("the project has no {}", field.label),
    }))
}

fn close(closer: &mut dyn Closer, title: &str, game: u64, is_sure: bool) -> Result<(), CliError> {
    let stopped = |why: String| {
        CliError::failed(format!(
            "{title} could not be asked for the subscriptions: {why}"
        ))
    };
    let all = closer.renewed(game).map_err(stopped)?;
    let count = match all.len() {
        1 => "1 subscription".to_owned(),
        count => format!("{count} subscriptions"),
    };
    let mut text =
        format!("At {title}, {count} of this single-player game may still be charged for.\n");
    if !is_sure || all.is_empty() {
        text.push_str(if all.is_empty() { AFTER } else { BEFORE });
        return crate::print(&text);
    }
    crate::print(&text)?;
    let mut left = Vec::new();
    for (at, one) in all.iter().enumerate() {
        if at > 0 && at % SAY_EACH == 0 {
            eprintln!("{at} of {} gone through", all.len());
        }
        left.extend(closer.cancel(game, one).err().map(|why| (one, why)));
    }
    let mut text = format!(
        "Cancelled: {}. Not cancelled yet: {}.\n",
        all.len() - left.len(),
        left.len()
    );
    if left.is_empty() {
        text.push_str(AFTER);
        return crate::print(&text);
    }
    for (one, why) in &left {
        let _ = writeln!(
            text,
            "  {} (subscription EXP-{}): {why}",
            one.name, one.item
        );
    }
    crate::print(&text)?;
    Err(CliError::failed(format!(
        "{} may still be charged for. Give this command again later, or cancel them at {title}",
        left.len()
    )))
}

const BEFORE: &str = "\
Nothing is changed. To cancel them all, give the same command with --yes.
  Each player keeps what they paid for to the end of the month, and nothing is refunded.
  It cannot be undone: a player would have to subscribe again.
  Stop selling subscriptions first, or players go on beginning new ones: take their prices out \
of the project and deploy the relay again.
";

const AFTER: &str = "\
None is left that may be charged for. If the relay still sells subscriptions, players may begin \
new ones: give this command again once it does not.
";

#[cfg(test)]
mod tests {
    use placewright_payments::Renewed;

    use super::*;

    struct Made {
        renewed: Result<Vec<Renewed>, String>,
        refuses: bool,
        cancelled: usize,
    }

    impl Closer for Made {
        fn renewed(&mut self, game: u64) -> Result<Vec<Renewed>, String> {
            assert_eq!(game, 9);
            self.renewed.clone()
        }

        fn cancel(&mut self, _: u64, one: &Renewed) -> Result<(), String> {
            if self.refuses && one.name == "I-2" {
                return Err("PayPal answered 503".to_owned());
            }
            self.cancelled += 1;
            Ok(())
        }
    }

    fn two() -> Made {
        let named = |name: &str| Renewed {
            item: 7,
            name: name.to_owned(),
        };
        Made {
            renewed: Ok(vec![named("I-1"), named("I-2")]),
            refuses: false,
            cancelled: 0,
        }
    }

    #[test]
    fn nothing_is_cancelled_before_the_developer_is_sure() {
        let mut made = two();
        close(&mut made, "PayPal", 9, false).unwrap();
        assert_eq!(made.cancelled, 0);
        close(&mut made, "PayPal", 9, true).unwrap();
        assert_eq!(made.cancelled, 2);
    }

    #[test]
    fn what_is_left_is_a_failure() {
        let mut made = two();
        made.refuses = true;
        let why = close(&mut made, "PayPal", 9, true).unwrap_err().to_string();
        assert!(why.starts_with("1 may still be charged for"), "{why}");
        assert_eq!(made.cancelled, 1, "one that fails keeps none back");
        made.renewed = Err("the connection was closed".to_owned());
        assert!(close(&mut made, "PayPal", 9, true).is_err());
    }
}
