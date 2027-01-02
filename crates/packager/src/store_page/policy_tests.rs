use placewright_pack::Logins;

use super::super::answers::{self, Of};
use super::*;

const PLAY: Seller = Seller {
    name: "google-play",
    title: "Google Play",
};
const PAYPAL: Seller = Seller {
    name: "paypal",
    title: "PayPal",
};

/// A game of this many parts: nothing of it, or all there is.
fn uses(all: bool) -> Uses {
    Uses {
        game: "Karts & <Friends>".to_owned(),
        developer: Some("Studio".to_owned()),
        contact: Some("help@example.com".to_owned()),
        alone: true,
        online: all,
        server: all.then(|| "https://play.example.com:8443".to_owned()),
        menu: true,
        app_alone: true,
        app_online: all,
        logins: Logins {
            guest: true,
            steam: all,
            google: all,
            email: all,
            ..Logins::default()
        },
        chat: all,
        admin_panel: all,
        plain: false,
        saves: all,
        player_keys: Vec::new(),
        untold_keys: Vec::new(),
        paid_alone: if all { vec![PLAY] } else { Vec::new() },
        paid_online: if all { vec![PAYPAL, PLAY] } else { Vec::new() },
        paid_monthly: all,
        monthly_alone: if all { vec![PAYPAL] } else { Vec::new() },
        asks: all,
        hosts: Default::default(),
        sends: all.then(|| "Scores go to <scores>.".to_owned()),
    }
}

/// Each thing a game does is in its policy, and nothing that it does not do.
#[test]
fn a_policy_says_what_the_game_does_and_nothing_else() {
    let (least, most) = (html(&uses(false), 0), html(&uses(true), 0));
    for (words, is_always) in [
        ("Karts &amp; &lt;Friends&gt;", true),
        ("mailto:help@example.com", true),
        ("id=\"delete\"", true),
        ("Clear data", true),
        ("no advertising", false),
        ("When you play online", false),
        ("IP address", false),
        ("Steam", false),
        ("your name there. We do not ask Google", false),
        ("register with an email address", false),
        ("in the chat goes through our server", false),
        ("PayPal, on its own page", false),
        ("scrambled form of your player number", false),
        ("PayPal or Google Play takes the price each month", false),
        (
            "while you play alone, PayPal takes the price each month",
            false,
        ),
        ("Cancel your subscriptions in the game first", false),
        ("A subscription you have is cancelled", false),
        ("list of sales, for 2 years", false),
        ("for 14 days", false),
        ("Older versions of it are deleted after 30 days", false),
        ("choose Delete account beside your name", false),
        (
            "log in at <a href=\"https://play.example.com:8443/delete-account\">",
            false,
        ),
        ("To delete one account on it alone", false),
        ("record of the sale, for 2 years", false),
        (
            "scrambled form of how you logged in, until the ban ends",
            false,
        ),
        ("Scores go to &lt;scores&gt;.", false),
    ] {
        if words == "no advertising" {
            // With scripts that send things, only the developer knows.
            assert!(least.contains(words) && !most.contains(words));
            continue;
        }
        assert!(most.contains(words), "{words}");
        assert_eq!(least.contains(words), is_always, "{words}");
    }
    for page in [&least, &most] {
        assert!(!page.contains('[') && !page.to_lowercase().contains("roblox"));
        for tag in ["p", "ul", "li", "h2", "body", "html"] {
            let count = |mark: &str| page.matches(mark).count();
            let opened = count(&format!("<{tag}>")) + count(&format!("<{tag} "));
            assert_eq!(opened, count(&format!("</{tag}>")), "{tag}");
        }
    }
    let nobody = Uses {
        developer: None,
        ..uses(false)
    };
    assert!(html(&nobody, 0).contains("[your name]"));
}

#[test]
fn a_file_the_developer_changed_is_told_from_ours() {
    let folder = std::env::temp_dir().join(format!("placewright-policy-{}", std::process::id()));
    let uses = uses(true);
    assert_eq!(stands(&folder, &uses), Stands::None);
    let path = write(&folder, &uses, 20_000).unwrap();
    assert_eq!(stands(&folder, &uses), Stands::Current, "on any later day");
    let quiet = Uses {
        chat: false,
        ..uses.clone()
    };
    assert_eq!(stands(&folder, &quiet), Stands::Old);
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace('\n', "\r\n")).unwrap();
    assert_eq!(stands(&folder, &uses), Stands::Current);
    std::fs::write(&path, text.replace("Studio", "Another")).unwrap();
    assert_eq!(stands(&folder, &uses), Stands::Own);
    std::fs::write(&path, "<html>mine</html>").unwrap();
    assert_eq!(stands(&folder, &uses), Stands::Own);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn dates_are_the_calendars() {
    for (day, text) in [
        (0, "1 January 1970"),
        (11_016, "29 February 2000"),
        (20_819, "1 January 2027"),
        (21_183, "31 December 2027"),
    ] {
        assert_eq!(date(day), text);
    }
}

/// The answers for a store say the same as the policy.
#[test]
fn the_answers_follow_from_what_the_game_does() {
    let least = uses(false);
    let alone = answers::data_safety(&least, Of::Alone, None);
    assert_eq!((alone.len(), alone[0].answer.as_str()), (1, "No"));

    let most = uses(true);
    let address = Some("https://example.com/privacy-policy");
    let online = answers::data_safety(&most, Of::Online, address);
    let of = |question: &str| {
        let found = online.iter().find(|one| one.question.contains(question));
        found.unwrap().answer.clone()
    };
    assert_eq!(
        of("Delete account"),
        "https://play.example.com:8443/delete-account"
    );
    assert_eq!(of("encrypted"), "Yes");
    for kind in ["Email address", "Purchase history", "in-app messages"] {
        assert!(of("Which data types").contains(kind), "{kind}");
    }
    let quiet = Uses {
        online: true,
        plain: true,
        ..least
    };
    let online = answers::data_safety(&quiet, Of::Online, None);
    let of = |question: &str| {
        let found = online.iter().find(|one| one.question.contains(question));
        found.unwrap().answer.clone()
    };
    assert_eq!(of("encrypted"), "No");
    assert!(
        of("Delete account").contains("#delete"),
        "guests have no login to give"
    );
    assert!(!of("Which data types").contains("Email"));
    assert!(!of("Which data types").contains("Purchase"));
    let rated = |uses: &Uses, of| answers::content_rating(uses, of)[2].answer.clone();
    assert_eq!(rated(&most, Of::Online), "Yes");
    assert_eq!(rated(&most, Of::Alone), "No");
    assert_eq!(rated(&quiet, Of::Online), "No");
}
