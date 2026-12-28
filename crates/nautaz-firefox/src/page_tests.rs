use super::*;
use serde_json::json;

const PAGE: &str = "page";

/// The page of the space with `/a` loaded in the realm `ra`.
fn loaded() -> Page {
    let mut page = Page::default();
    page.opened(PAGE);
    page.navigate("http://h/a");
    assert_eq!(
        started(&mut page, "na", "http://h/a"),
        ["started http://h/a"]
    );
    page.navigate_answered();
    realm(&mut page, "ra");
    assert_eq!(
        commit(&mut page, "na", "http://h/a"),
        ["committed http://h/a"]
    );
    assert_eq!(load(&mut page, "na", "http://h/a"), ["loaded http://h/a"]);
    page
}

fn said(outputs: Vec<Output>) -> Vec<String> {
    outputs
        .into_iter()
        .map(|output| match output {
            Output::Close(context) => format!("close {context}"),
            Output::Decline(request) => format!("decline {request}"),
            Output::Tell(event) => match event {
                ExecutorEvent::Started { url } => format!("started {url}"),
                ExecutorEvent::Committed { url } => format!("committed {url}"),
                ExecutorEvent::AddressChanged { url } => format!("address {url}"),
                ExecutorEvent::Title { title } => format!("title {title}"),
                ExecutorEvent::Loaded { url } => format!("loaded {url}"),
                ExecutorEvent::Failed { url, error } => format!("failed {url} {error}"),
                ExecutorEvent::Crashed { .. } => "crashed".into(),
            },
        })
        .collect()
}

fn of(page: &mut Page, name: &str, navigation: &str, url: &str) -> Vec<String> {
    let params = json!({"context": PAGE, "navigation": navigation, "url": url});
    said(page.event(&format!("browsingContext.{name}"), &params))
}
fn started(page: &mut Page, navigation: &str, url: &str) -> Vec<String> {
    of(page, "navigationStarted", navigation, url)
}
fn commit(page: &mut Page, navigation: &str, url: &str) -> Vec<String> {
    of(page, "navigationCommitted", navigation, url)
}
fn load(page: &mut Page, navigation: &str, url: &str) -> Vec<String> {
    of(page, "load", navigation, url)
}
fn realm(page: &mut Page, realm: &str) {
    let params = json!({"context": PAGE, "sandbox": "nautaz", "realm": realm, "type": "window"});
    assert!(page.event("script.realmCreated", &params).is_empty());
}
fn title(page: &mut Page, realm: &str, title: &str) -> Vec<String> {
    let params = json!({"channel": CHANNEL, "data": {"type": "string", "value": title},
        "source": {"context": PAGE, "realm": realm}});
    said(page.event("script.message", &params))
}

#[test]
fn m16_a_navigation_is_told_in_order() {
    let mut page = loaded();
    assert_eq!(page.context(), Some(PAGE));
    // By the page itself, with a redirect on the way.
    assert_eq!(
        started(&mut page, "nb", "http://h/r"),
        ["started http://h/r"]
    );
    assert_eq!(
        commit(&mut page, "nb", "http://h/b"),
        ["committed http://h/b"]
    );
    assert_eq!(load(&mut page, "nb", "http://h/b"), ["loaded http://h/b"]);
}

#[test]
fn m16_other_tabs_are_closed_and_never_speak_for_the_page() {
    let mut page = loaded();
    let made =
        json!({"context": "popup", "parent": null, "url": "about:blank", "originalOpener": PAGE});
    assert_eq!(
        said(page.event("browsingContext.contextCreated", &made)),
        ["close popup"]
    );
    // Frames are part of the page.
    let frame = json!({"context": "frame", "parent": PAGE, "url": "http://h/f"});
    assert!(
        page.event("browsingContext.contextCreated", &frame)
            .is_empty()
    );
    for context in ["popup", "frame"] {
        for name in [
            "navigationStarted",
            "navigationCommitted",
            "load",
            "historyUpdated",
            "contextDestroyed",
        ] {
            let params = json!({"context": context, "navigation": "x", "url": "http://h/x"});
            assert!(
                page.event(&format!("browsingContext.{name}"), &params)
                    .is_empty(),
                "{name}"
            );
        }
    }
    // The page itself is announced again on subscription.
    let own = json!({"context": PAGE, "parent": null, "url": "about:blank"});
    assert!(
        page.event("browsingContext.contextCreated", &own)
            .is_empty()
    );
}

#[test]
fn m16_an_answer_belongs_to_the_document_of_its_realm() {
    let mut page = loaded();
    assert_eq!(page.place("ra"), Place::Current);
    started(&mut page, "nb", "http://h/b");
    assert_eq!(
        page.place("ra"),
        Place::Current,
        "still there while the next one loads"
    );
    // Firefox makes the new document before it says so.
    realm(&mut page, "rb0");
    realm(&mut page, "rb");
    assert_eq!(page.place("rb"), Place::Ahead);
    assert_eq!(page.place("ra"), Place::Current);
    commit(&mut page, "nb", "http://h/b");
    assert_eq!(page.place("rb"), Place::Current);
    for gone in ["ra", "rb0", "unknown"] {
        assert_eq!(page.place(gone), Place::Gone, "{gone}");
    }
}

#[test]
fn m16_a_realm_nobody_announced_is_learnt_only_when_nothing_moves() {
    let mut page = Page::default();
    page.opened(PAGE);
    assert_eq!(
        page.place("r0"),
        Place::Current,
        "the empty page of a new space"
    );
    assert_eq!(page.place("r1"), Place::Gone);
    let mut page = Page::default();
    page.opened(PAGE);
    started(&mut page, "na", "http://h/a");
    assert_eq!(page.place("r0"), Place::Gone, "it may be either document");
}

#[test]
fn m16_the_title_follows_its_document() {
    let mut page = loaded();
    assert_eq!(title(&mut page, "ra", "One"), ["title One"]);
    started(&mut page, "nb", "http://h/b");
    realm(&mut page, "rb");
    assert!(title(&mut page, "rb", "early").is_empty());
    assert!(title(&mut page, "rb", "Two").is_empty());
    assert_eq!(
        commit(&mut page, "nb", "http://h/b"),
        ["committed http://h/b", "title Two"]
    );
    assert!(title(&mut page, "ra", "late").is_empty());
    assert_eq!(title(&mut page, "rb", ""), ["title "]);
    // Another channel or something that is not text says nothing.
    let other = json!({"channel": "x", "data": {"type": "string", "value": "t"}, "source": {"realm": "rb"}});
    assert!(page.event("script.message", &other).is_empty());
    let number = json!({"channel": CHANNEL, "data": {"type": "number", "value": 1}, "source": {"realm": "rb"}});
    assert!(page.event("script.message", &number).is_empty());
}

#[test]
fn m16_fragments_and_history_keep_the_document() {
    let mut page = loaded();
    assert_eq!(
        of(&mut page, "fragmentNavigated", "f", "http://h/a#x"),
        ["address http://h/a#x"]
    );
    assert_eq!(
        of(&mut page, "historyUpdated", "", "http://h/p"),
        ["address http://h/p"]
    );
    assert_eq!(page.place("ra"), Place::Current);
    // Asked for by Nautaz: a whole navigation for it, without a new document.
    page.navigate("http://h/p#y");
    assert!(!page.progressed());
    assert_eq!(
        of(&mut page, "fragmentNavigated", "f2", "http://h/p#y"),
        [
            "started http://h/p#y",
            "address http://h/p#y",
            "loaded http://h/p#y"
        ]
    );
    assert!(page.progressed());
    page.navigate_answered();
    assert_eq!(page.place("ra"), Place::Current);
}

#[test]
fn m16_an_error_page_is_a_failed_load() {
    let mut page = loaded();
    page.navigate("http://no.invalid/");
    started(&mut page, "nb", "http://no.invalid/");
    page.navigate_answered();
    let error = "about:neterror?e=dnsNotFound&u=http%3A//no.invalid/&c=UTF-8&d=We%20can";
    assert_eq!(
        commit(&mut page, "nb", error),
        [
            "committed http://no.invalid/",
            "failed http://no.invalid/ dnsNotFound"
        ]
    );
    // What follows from the same failure is not told again.
    assert!(page.navigate_failed("NS_ERROR_UNKNOWN_HOST").is_empty());
    assert!(load(&mut page, "nb", error).is_empty());
    assert!(of(&mut page, "navigationFailed", "nb", "http://no.invalid/").is_empty());
    assert_eq!(page.place("ra"), Place::Gone);
}

#[test]
fn m16_a_refused_port_fails_without_ever_starting() {
    let mut page = loaded();
    page.navigate("http://h:1/");
    let error = "about:neterror?e=deniedPortAccess&u=http%3A//h%3A1/&c=UTF-8";
    assert_eq!(
        commit(&mut page, "nb", error),
        [
            "started http://h:1/",
            "committed http://h:1/",
            "failed http://h:1/ deniedPortAccess"
        ]
    );
    assert!(page.progressed());
}

#[test]
fn m16_a_navigation_without_a_document_fails_and_keeps_the_page() {
    // 204: Firefox says it only as the answer to the command.
    let mut page = loaded();
    page.navigate("http://h/204");
    started(&mut page, "nb", "http://h/204");
    page.navigate_answered();
    assert_eq!(
        said(page.navigate_failed("NS_BINDING_ABORTED")),
        ["failed http://h/204 NS_BINDING_ABORTED"]
    );
    assert!(of(&mut page, "navigationFailed", "nb", "http://h/204").is_empty());
    assert_eq!(page.place("ra"), Place::Current);
    // Started by the page.
    started(&mut page, "nc", "http://h/c");
    assert_eq!(
        of(&mut page, "navigationFailed", "nc", "http://h/c"),
        ["failed http://h/c NS_BINDING_ABORTED"]
    );
    // Refused before it started: the caller answers the command with it.
    page.navigate("http://h/d");
    assert!(page.navigate_failed("invalid argument").is_empty());
    assert!(!page.progressed());
}

#[test]
fn m16_a_download_is_a_failed_load() {
    let mut page = loaded();
    started(&mut page, "nb", "http://h/x.zip");
    assert_eq!(
        of(&mut page, "downloadWillBegin", "nb", "http://h/x.zip"),
        ["failed http://h/x.zip downloads are refused"]
    );
    // One that does not replace the page only does not happen.
    assert!(of(&mut page, "downloadWillBegin", "nz", "http://h/y.zip").is_empty());
}

#[test]
fn m16_a_navigation_that_replaces_another_is_not_a_failure() {
    let mut page = loaded();
    started(&mut page, "slow", "http://h/slow");
    page.navigate("http://h/b");
    assert!(of(&mut page, "navigationFailed", "slow", "http://h/slow").is_empty());
    assert_eq!(
        started(&mut page, "nb", "http://h/b"),
        ["started http://h/b"]
    );
}

#[test]
fn m16_a_load_that_stops_halfway_ends_loading() {
    let mut page = loaded();
    started(&mut page, "nb", "http://h/b");
    realm(&mut page, "rb");
    commit(&mut page, "nb", "http://h/b");
    // `window.stop()`, or another navigation while an image was loading.
    assert_eq!(
        of(&mut page, "navigationFailed", "nb", "http://h/b"),
        ["loaded http://h/b"]
    );
    assert!(load(&mut page, "nb", "http://h/b").is_empty());
    assert_eq!(page.place("rb"), Place::Current);
}

#[test]
fn m16_a_dead_page_is_said_once_and_a_navigation_brings_it_back() {
    let mut page = loaded();
    assert!(!page.crashed());
    // Firefox puts an empty page there and repeats the navigation it had.
    assert_eq!(commit(&mut page, "na", "about:blank"), ["crashed"]);
    assert!(page.crashed());
    assert_eq!(page.place("ra"), Place::Gone);
    assert!(commit(&mut page, "na", "about:tabcrashed?e=tabcrashed").is_empty());
    page.navigate("http://h/b");
    assert_eq!(
        started(&mut page, "nb", "http://h/b"),
        ["started http://h/b"]
    );
    realm(&mut page, "rb");
    assert_eq!(
        commit(&mut page, "nb", "http://h/b"),
        ["committed http://h/b"]
    );
    assert!(!page.crashed());
    assert_eq!(
        commit(&mut page, "nc", "about:tabcrashed?e=tabcrashed&u=x"),
        ["crashed"]
    );
    // Its tab is gone: it has to be opened again.
    let mut page = loaded();
    let gone = json!({"context": PAGE, "parent": null, "url": "http://h/a"});
    assert_eq!(
        said(page.event("browsingContext.contextDestroyed", &gone)),
        ["crashed"]
    );
    assert_eq!(page.context(), None);
    page.opened("other");
    assert!(!page.crashed());
}

#[test]
fn m16_events_without_their_fields_are_ignored() {
    let mut page = loaded();
    for name in [
        "navigationStarted",
        "navigationCommitted",
        "load",
        "contextCreated",
        "fragmentNavigated",
        "navigationFailed",
    ] {
        assert!(
            page.event(&format!("browsingContext.{name}"), &json!({}))
                .is_empty(),
            "{name}"
        );
        assert!(
            page.event(
                &format!("browsingContext.{name}"),
                &json!({"context": PAGE})
            )
            .is_empty(),
            "{name}"
        );
    }
    assert!(
        page.event("script.realmCreated", &json!({"context": PAGE}))
            .is_empty()
    );
    assert!(
        page.event("log.entryAdded", &json!({"context": PAGE}))
            .is_empty()
    );
}

#[test]
fn m16_the_document_of_a_failed_navigation_never_comes() {
    let mut page = loaded();
    started(&mut page, "nb", "http://h/b");
    realm(&mut page, "rb");
    assert_eq!(page.place("rb"), Place::Ahead);
    of(&mut page, "navigationFailed", "nb", "http://h/b");
    assert_eq!(page.place("rb"), Place::Gone);
    page.navigate("http://h/c");
    started(&mut page, "nc", "http://h/c");
    realm(&mut page, "rc");
    page.navigate_answered();
    page.navigate_failed("NS_BINDING_ABORTED");
    assert_eq!(page.place("rc"), Place::Gone);
    assert_eq!(page.place("ra"), Place::Current);
}

#[test]
fn m16_the_error_of_a_command_is_not_the_one_of_a_later_navigation() {
    let mut page = loaded();
    page.navigate("http://h/slow");
    started(&mut page, "slow", "http://h/slow");
    page.navigate_answered();
    // The page itself goes elsewhere meanwhile.
    assert_eq!(
        of(&mut page, "navigationFailed", "slow", "http://h/slow"),
        ["failed http://h/slow NS_BINDING_ABORTED"]
    );
    started(&mut page, "nb", "http://h/b");
    assert!(page.navigate_failed("interrupted").is_empty());
    assert_eq!(
        commit(&mut page, "nb", "http://h/b"),
        ["committed http://h/b"]
    );
}

#[test]
fn m16_a_password_question_of_the_server_is_declined() {
    let mut page = loaded();
    // By the page, a frame or a popup: nobody could answer the dialog of Firefox.
    for context in [json!(PAGE), json!("frame"), Value::Null] {
        let asked = json!({"context": context, "isBlocked": true, "request": {"request": "17"}});
        assert_eq!(
            page.event("network.authRequired", &asked),
            [Output::Decline("17".into())]
        );
    }
    for wrong in [
        json!({"request": {"request": "17"}}),
        json!({"isBlocked": true}),
    ] {
        assert!(page.event("network.authRequired", &wrong).is_empty());
    }
}
