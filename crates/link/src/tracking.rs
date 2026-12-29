// SPDX-FileCopyrightText: MailCraft contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The tracking codes taken off a link when it is opened or its address copied: our own list,
//! each entry checked against its company's public documentation, and the links left alone.
//! Built in, never downloaded, and not taken from any other program's list.
//!
//! Not on the list: Instagram's `igshid` (nothing published about it) and Marketo's `mkt_tok`
//! (its pages need it: forms are filled in and unsubscribing works by it,
//! <https://experienceleague.adobe.com/en/docs/experience-cloud-kcs/kbarticles/ka-28213>).

use crate::WebLink;

/// Every name beginning so is Google Analytics' campaign tagging:
/// <https://support.google.com/analytics/answer/10917952>
const PREFIX: &str = "utm_";

const CODES: [&str; 17] = [
    // Google Ads: <https://support.google.com/google-ads/answer/9744275>
    "gclid",
    // Google Ads on iOS: <https://support.google.com/google-ads/answer/10417364>
    "gbraid",
    "wbraid",
    // Campaign Manager 360: <https://support.google.com/campaignmanager/answer/9182069>
    "dclid",
    // Meta: <https://developers.facebook.com/documentation/ads-commerce/conversions-api/parameters/fbp-and-fbc>
    "fbclid",
    // Microsoft Advertising: <https://learn.microsoft.com/en-us/advertising/guides/uet-conversion-api-integration>
    "msclkid",
    // TikTok: <https://ads.tiktok.com/help/article/tiktok-click-id>
    "ttclid",
    // X: <https://docs.x.com/x-ads-api/measurement/web-conversions>
    "twclid",
    // LinkedIn: <https://learn.microsoft.com/en-us/linkedin/marketing/conversions/enabling-first-party-cookies>
    "li_fat_id",
    // Yandex: <https://yandex.com/support/metrica/en/data/yclid.html>
    "yclid",
    // Mailchimp: <https://mailchimp.com/developer/marketing/docs/e-commerce/>
    "mc_cid",
    "mc_eid",
    // HubSpot: <https://knowledge.hubspot.com/email/links-in-emails-or-ctas-lead-to-an-error-page>
    "_hsenc",
    "_hsmi",
    // Vero: <https://help.getvero.com/vero-1/customers/what-is-vero_id>
    "vero_id",
    // Omeda: <https://knowledgebase.omeda.com/omedaclientkb/cdp-olytics-overview>
    "oly_enc_id",
    "oly_anon_id",
];

/// Hosts (and those under them) whose links are never touched.
const LEFT_ALONE: [&str; 33] = [
    // Security services that rewrite links: what they check or sign is the whole address.
    "safelinks.protection.outlook.com",
    "safelinks.protection.office365.us",
    "urldefense.com",
    "urldefense.us",
    "urldefense.proofpoint.com",
    "mimecast.com",
    "mimecastprotect.com",
    "linkprotect.cudasvc.com",
    "secure-web.cisco.com",
    // Meetings.
    "teams.microsoft.com",
    "teams.microsoft.us",
    "teams.live.com",
    "teams.cloud.microsoft",
    "zoom.us",
    "zoomgov.com",
    "meet.google.com",
    "webex.com",
    "gotomeeting.com",
    "gotomeet.me",
    "meet.goto.com",
    "whereby.com",
    "meet.jit.si",
    "join.skype.com",
    // Signing in.
    "login.microsoftonline.com",
    "login.microsoft.com",
    "login.live.com",
    "accounts.google.com",
    "login.yahoo.com",
    "api.login.yahoo.com",
    "appleid.apple.com",
    // MailCraft's own.
    "mailcraft.work",
    "mailcraft.me",
    "mailcraft.pro",
];

/// Path segments of a page that signs in.
const SIGN_IN: [&str; 9] = ["login", "signin", "sign-in", "sign_in", "oauth", "oauth2", "authorize", "sso", "saml"];

/// Words that say a link takes the owner off a list or to their choices.
const UNSUBSCRIBE: [&str; 6] = ["unsub", "optout", "opt-out", "opt_out", "opt out", "preference"];

fn is_code(name: &str) -> bool {
    name.get(..PREFIX.len()).is_some_and(|start| start.eq_ignore_ascii_case(PREFIX)) || CODES.iter().any(|c| name.eq_ignore_ascii_case(c))
}

fn name_of(pair: &str) -> &str {
    pair.split_once('=').map_or(pair, |(name, _)| name)
}

/// `params` (between `&`) without the codes: `None` when it holds none. A fragment's has to have
/// a `=`, or a heading such as `#utm_guide` would go.
fn strip(params: &str, fragment: bool) -> Option<String> {
    let code = |pair: &str| (!fragment || pair.contains('=')) && is_code(name_of(pair));
    if !params.split('&').any(code) {
        return None;
    }
    Some(params.split('&').filter(|pair| !code(pair)).collect::<Vec<_>>().join("&"))
}

/// `%XX` read back, the rest as it is, in lower case: only to decide what to leave alone.
fn readable(text: &str) -> String {
    let mut bytes = text.bytes();
    let mut out = Vec::with_capacity(text.len());
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let mut ahead = bytes.clone();
            if let (Some(hi), Some(lo)) = (ahead.next().and_then(hex), ahead.next().and_then(hex)) {
                out.push(hi * 16 + lo);
                bytes = ahead;
                continue;
            }
        }
        out.push(b);
    }
    String::from_utf8_lossy(&out).to_ascii_lowercase()
}

fn hex(b: u8) -> Option<u8> {
    char::from(b).to_digit(16).and_then(|d| u8::try_from(d).ok())
}

/// Whether the link is one that is never touched.
fn left_alone(link: &WebLink, path: &str, query: &str, fragment: &str) -> bool {
    let host = link.host().trim_end_matches('.');
    if LEFT_ALONE.iter().any(|d| host.strip_suffix(d).is_some_and(|head| head.is_empty() || head.ends_with('.'))) {
        return true;
    }
    let path = readable(path);
    if host.strip_prefix("www.").unwrap_or(host) == "github.com" && (path == "/ucslabs/mailcraft" || path.starts_with("/ucslabs/mailcraft/")) {
        return true;
    }
    if path.split('/').any(|segment| SIGN_IN.contains(&segment)) {
        return true;
    }
    // (A route after `#` has a `?` of its own.)
    let pairs = || query.split('&').chain(fragment.split(['&', '?']));
    let names: Vec<String> = pairs().map(|pair| readable(name_of(pair))).collect();
    let named = |list: &[&str]| names.iter().any(|n| list.contains(&n.as_str()));
    if named(&["sig", "signature", "sign", "hmac", "x-amz-signature", "x-goog-signature", "redirect_uri"])
        || (named(&["expires"]) && named(&["key", "keyid", "key-pair-id", "awsaccesskeyid", "googleaccessid", "accesskeyid", "token"]))
    {
        return true;
    }
    // The host, the path and what is not a code: a campaign's own name says nothing.
    let kept = pairs().filter(|pair| !is_code(name_of(pair))).map(readable);
    std::iter::once(host.to_string()).chain([path.clone()]).chain(kept).any(|part| UNSUBSCRIBE.iter().any(|word| part.contains(word)))
}

/// `link` with the tracking codes of its query and of what follows `#` taken off; `None` when
/// there is none to take off, or the link is one that is left alone: unsubscribing and
/// preferences, signed addresses, security services' rewrites, meetings, signing in and
/// MailCraft's own. Nothing else changes: the rest, its order and its escapes stay as they are,
/// and `?` or `#` goes only when nothing is left after it.
pub fn without_tracking_codes(link: &WebLink) -> Option<WebLink> {
    let text = link.as_str();
    let (before, fragment) = text.split_once('#').map_or((text, None), |(b, f)| (b, Some(f)));
    let (base, query) = before.split_once('?').map_or((before, None), |(b, q)| (b, Some(q)));
    // The path: after `scheme://authority`.
    let path = base.split_once("://").and_then(|(_, rest)| rest.find('/').and_then(|at| rest.get(at..))).unwrap_or("");
    let new_query = query.and_then(|q| strip(q, false));
    let new_fragment = fragment.and_then(|f| match f.split_once('?') {
        Some((route, params)) => strip(params, true).map(|p| if p.is_empty() { route.to_string() } else { format!("{route}?{p}") }),
        None => strip(f, true),
    });
    if (new_query.is_none() && new_fragment.is_none()) || left_alone(link, path, query.unwrap_or(""), fragment.unwrap_or("")) {
        return None;
    }
    let mut out = base.to_string();
    for (mark, new, old) in [('?', new_query, query), ('#', new_fragment, fragment)] {
        let part = match &new {
            Some(new) if new.is_empty() => None,
            Some(new) => Some(new.as_str()),
            None => old,
        };
        if let Some(part) = part {
            out.push(mark);
            out.push_str(part);
        }
    }
    Some(WebLink { text: out, host: link.host.clone(), https: link.https })
}

#[cfg(test)]
#[path = "tracking_tests.rs"]
mod tracking_tests;
