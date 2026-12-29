// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
use proptest::prelude::*;

use crate::{WebLink, without_tracking_codes};

fn cleaned(url: &str) -> Option<String> {
    without_tracking_codes(&WebLink::parse(url).unwrap()).map(WebLink::into_string)
}

#[test]
fn every_code_on_the_list_is_taken_off() {
    for code in [
        "utm_source",
        "utm_medium",
        "utm_anything",
        "gclid",
        "gbraid",
        "wbraid",
        "dclid",
        "fbclid",
        "msclkid",
        "ttclid",
        "twclid",
        "li_fat_id",
        "yclid",
        "mc_cid",
        "mc_eid",
        "_hsenc",
        "_hsmi",
        "vero_id",
        "oly_enc_id",
        "oly_anon_id",
    ] {
        let upper = code.to_ascii_uppercase();
        for name in [code, upper.as_str()] {
            assert_eq!(cleaned(&format!("https://shop.example/a?{name}=x1")).as_deref(), Some("https://shop.example/a"), "{name}");
            assert_eq!(
                cleaned(&format!("https://shop.example/a?id=7&{name}=x1&b=%2F+%20")).as_deref(),
                Some("https://shop.example/a?id=7&b=%2F+%20"),
                "{name}"
            );
        }
    }
}

#[test]
fn what_is_not_on_the_list_stays() {
    for url in [
        "https://shop.example/a",
        "https://shop.example/a?",
        "https://shop.example/a?id=7&ref=x&si=y",
        // (A page needs Marketo's; Instagram publishes nothing about its.)
        "https://shop.example/a?mkt_tok=abc&igshid=def",
        "https://shop.example/a?xutm_source=1&gclidx=2&fbclid_x=3",
        "https://shop.example/utm_source=1/gclid",
        "https://shop.example/a#utm_parameters",
        "https://shop.example/a?url=https%3A%2F%2Fb.example%2F%3Futm_source%3D1",
        "https://shop.example/a?utm%5Fsource=1",
    ] {
        assert_eq!(cleaned(url), None, "{url}");
    }
}

#[test]
fn only_what_was_taken_off_goes() {
    for (from, to) in [
        ("https://u@shop.example:8443/a/b?utm_source=1&q=a+b&&x", "https://u@shop.example:8443/a/b?q=a+b&&x"),
        ("https://shop.example/a?q=1&utm_source=1", "https://shop.example/a?q=1"),
        ("http://shop.example/a?gclid#part", "http://shop.example/a#part"),
        ("https://shop.example/a?utm_source=1&", "https://shop.example/a"),
        ("https://shop.example/a?utm_source=1#top", "https://shop.example/a#top"),
        ("https://shop.example/a#utm_source=1&utm_medium=2", "https://shop.example/a"),
        ("https://shop.example/a?q=1#tab=2&fbclid=3", "https://shop.example/a?q=1#tab=2"),
        ("https://shop.example/a#/page?utm_source=1", "https://shop.example/a#/page"),
        ("https://shop.example/a#/page?x=1&utm_source=1", "https://shop.example/a#/page?x=1"),
    ] {
        assert_eq!(cleaned(from).as_deref(), Some(to), "{from}");
    }
}

#[test]
fn links_that_are_left_alone() {
    for url in [
        // Unsubscribing and preferences.
        "https://list.example/unsubscribe?utm_source=1",
        "https://unsub.example/a?utm_source=1",
        "https://list.example/a?action=Opt-Out&utm_source=1",
        "https://list.example/opt_out/7?utm_source=1",
        "https://list.example/opt%20out?utm_source=1",
        "https://list.example/email-preferences?utm_source=1",
        "https://list.example/a?unsubscribe=1&utm_source=1",
        "https://list.example/a#/unsubscribe?utm_source=1",
        // Signed.
        "https://files.example/a?sig=abc&utm_source=1",
        "https://files.example/a?Signature=abc&utm_source=1",
        "https://files.example/a?HMAC=abc&utm_source=1",
        "https://files.example/a?X-Amz-Signature=abc&utm_source=1",
        "https://files.example/a?X-Goog-Signature=abc&utm_source=1",
        "https://files.example/a?Expires=1&Key-Pair-Id=K&utm_source=1",
        "https://files.example/a?utm_source=1#sig=abc",
        // Security services' rewrites.
        "https://eur01.safelinks.protection.outlook.com/?url=x&utm_source=1",
        "https://urldefense.com/v3/__https://a.example/__;!!x?utm_source=1",
        "https://urldefense.proofpoint.com/v2/url?u=x&utm_source=1",
        "https://protect-eu.mimecast.com/s/abc?utm_source=1",
        "https://linkprotect.cudasvc.com/url?a=x&utm_source=1",
        // Meetings.
        "https://teams.microsoft.com/l/meetup-join/19?utm_source=1",
        "https://teams.live.com/meet/1?utm_source=1",
        "https://acme.zoom.us/j/1?pwd=x&utm_source=1",
        "https://meet.google.com/abc-defg-hij?utm_source=1",
        "https://acme.webex.com/meet/a?utm_source=1",
        // Signing in, and MailCraft's own.
        "https://login.microsoftonline.com/common/oauth2/v2.0/authorize?utm_source=1",
        "https://accounts.google.com/o/oauth2/auth?utm_source=1",
        "https://shop.example/login?utm_source=1",
        "https://shop.example/a?client_id=1&redirect_uri=x&utm_source=1",
        "https://mailcraft.work/?utm_source=1",
        "https://github.com/UCSLabs/mailcraft/releases?utm_source=1",
    ] {
        assert_eq!(cleaned(url), None, "{url}");
    }
    // Only the host itself or one under it.
    assert!(cleaned("https://notzoom.us/j/1?utm_source=1").is_some());
    assert!(cleaned("https://zoom.us.example/j/1?utm_source=1").is_some());
    assert!(cleaned("https://github.com/other/repo?utm_source=1").is_some());
    // A code's own value says nothing about the link.
    assert!(cleaned("https://shop.example/a?utm_campaign=unsubscribe-less").is_some());
}

proptest! {
    #[test]
    fn any_query_is_cleaned_once_and_keeps_host_and_path(
        path in "[a-z0-9/._-]{0,30}",
        tail in "(\\?|#)?(([a-z_=%#?]|utm_|gclid|sig|&){0,40})",
    ) {
        if let Some(link) = WebLink::parse(&format!("https://shop.example/{path}{tail}"))
            && let Some(clean) = without_tracking_codes(&link)
        {
            prop_assert_eq!(clean.host(), link.host());
            prop_assert_eq!(clean.as_str().split(['?', '#']).next(), link.as_str().split(['?', '#']).next());
            prop_assert!(clean.as_str().len() < link.as_str().len());
            prop_assert_eq!(without_tracking_codes(&clean), None);
            prop_assert_eq!(WebLink::parse(clean.as_str()), Some(clean));
        }
    }

    #[test]
    fn junk_addresses_never_panic(text in "\\PC{0,200}") {
        for url in [text.clone(), format!("https://a.example/?{text}"), format!("https://a.example/#{text}")] {
            if let Some(link) = WebLink::parse(&url) {
                let _ = without_tracking_codes(&link);
            }
        }
    }
}
