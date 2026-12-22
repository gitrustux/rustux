// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by the GNU General Public License,
// version 2 (NetSurf's), found in userspace/ports/netsurf/src/COPYING.

//! The ad and tracker blocker (2026-12-22, plan 0.2.58's M-ad;
//! docs/BROWSER.md "Blocking ads and trackers"). With Servo every request
//! a page makes passes the window first (`load_web_resource`): one to a
//! known ad or tracking host, from a page of another site, fails as a
//! network error, as uBlock's or Firefox's lists make it. A list of hosts,
//! not EasyList's rules: the hosts of the networks that serve most ads and
//! trackers, and the user's own (`blocklist.txt` in the app's config
//! folder: a host a line, `@@host` never blocked). The page itself, and
//! anything from its own site, is never blocked; neither is a site the
//! user allowed (the site's menu: `ads-allowed.txt`). Off in the settings
//! (Privacy), or `block_ads=0` in browser.conf.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// The hosts blocked, a domain and everything below it
const HOSTS: &[&str] = &[
    // advertising networks
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "amazon-adsystem.com",
    "adnxs.com",
    "adsrvr.org",
    "criteo.com",
    "criteo.net",
    "taboola.com",
    "outbrain.com",
    "rubiconproject.com",
    "pubmatic.com",
    "openx.net",
    "casalemedia.com",
    "smartadserver.com",
    "teads.tv",
    "moatads.com",
    "media.net",
    "advertising.com",
    "adform.net",
    "yieldmo.com",
    "sharethrough.com",
    "33across.com",
    "indexww.com",
    "bidswitch.net",
    "contextweb.com",
    "lijit.com",
    "revcontent.com",
    "mgid.com",
    "zemanta.com",
    "adroll.com",
    "quantserve.com",
    "serving-sys.com",
    "innovid.com",
    "spotxchange.com",
    "springserve.com",
    "3lift.com",
    "gumgum.com",
    "propellerads.com",
    "popads.net",
    "exoclick.com",
    // trackers and analytics
    "google-analytics.com",
    "googletagmanager.com",
    "googletagservices.com",
    "scorecardresearch.com",
    "hotjar.com",
    "mixpanel.com",
    "segment.io",
    "segment.com",
    "amplitude.com",
    "fullstory.com",
    "mouseflow.com",
    "crazyegg.com",
    "newrelic.com",
    "nr-data.net",
    "chartbeat.com",
    "chartbeat.net",
    "parsely.com",
    "bluekai.com",
    "krxd.net",
    "demdex.net",
    "omtrdc.net",
    "everesttech.net",
    "rlcdn.com",
    "agkn.com",
    "tapad.com",
    "mathtag.com",
    "bounceexchange.com",
    "branch.io",
    "adsafeprotected.com",
    "doubleverify.com",
    "connect.facebook.net",
    "ads.linkedin.com",
    "analytics.tiktok.com",
    "ads-twitter.com",
    "static.ads-twitter.com",
    "analytics.twitter.com",
    "bat.bing.com",
    "clarity.ms",
    "yandex.ru/metrika",
    "mc.yandex.ru",
];

struct Blocker {
    on: bool,
    hosts: HashSet<String>,
    never: HashSet<String>,
    allowed: HashSet<String>,
    /// Blocked on each tab's page (its webview), with the page they were for
    counts: HashMap<u64, (String, usize)>,
}

thread_local! {
    static B: RefCell<Option<Blocker>> = const { RefCell::new(None) };
}

fn allowed_path() -> std::path::PathBuf {
    crate::store::data_dir().join("ads-allowed.txt")
}

/// Read the lists (at start; again when the user's change them)
pub fn init(on: bool) {
    let mut hosts: HashSet<String> = HOSTS.iter().filter(|h| !h.contains('/')).map(|h| h.to_string()).collect();
    let mut never = HashSet::new();
    let own = std::fs::read_to_string(crate::store::config_dir().join("blocklist.txt")).unwrap_or_default();
    for l in own.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let l = l.to_ascii_lowercase();
        if let Some(h) = l.strip_prefix("@@") {
            never.insert(h.trim_start_matches("*.").to_string());
        } else {
            hosts.insert(l.trim_start_matches("*.").trim_start_matches("||").trim_end_matches('^').to_string());
        }
    }
    let allowed = std::fs::read_to_string(allowed_path()).unwrap_or_default().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    let n = hosts.len();
    B.with(|b| *b.borrow_mut() = Some(Blocker { on, hosts, never, allowed, counts: HashMap::new() }));
    crate::say(&format!("blocker: {} ({n} hosts)", if on { "on" } else { "off" }));
}

pub fn set_on(on: bool) {
    B.with(|b| {
        if let Some(b) = b.borrow_mut().as_mut() {
            b.on = on;
        }
    });
}

/// The site a host belongs to (its registrable domain, roughly: the last
/// two labels, three under a country's second level such as co.uk)
pub fn site_of(host: &str) -> String {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    let labels: Vec<&str> = h.split('.').collect();
    if labels.len() <= 2 || h.parse::<std::net::IpAddr>().is_ok() {
        return h;
    }
    let n = labels.len();
    let second = labels[n - 2];
    let take = if labels[n - 1].len() == 2 && second.len() <= 3 && n >= 3 { 3 } else { 2 };
    labels[n - take..].join(".")
}

fn listed(set: &HashSet<String>, host: &str) -> bool {
    let mut h = host;
    loop {
        if set.contains(h) {
            return true;
        }
        match h.find('.') {
            Some(i) => h = &h[i + 1..],
            None => return false,
        }
    }
}

/// Whether a request to url from the page page_url (on tab id) is blocked;
/// counted for the page if it is
pub fn blocked(id: u64, url: &url::Url, page_url: Option<&url::Url>) -> bool {
    let Some(host) = url.host_str() else { return false };
    let host = host.to_ascii_lowercase();
    let page_host = page_url.and_then(|p| p.host_str()).map(|h| h.to_ascii_lowercase()).unwrap_or_default();
    B.with(|b| {
        let mut b = b.borrow_mut();
        let Some(b) = b.as_mut() else { return false };
        if !b.on || page_host.is_empty() || site_of(&host) == site_of(&page_host) {
            return false;
        }
        if page_url.and_then(|p| crate::store::site(p.as_str())).is_some_and(|s| b.allowed.contains(&s)) || listed(&b.never, &host) || !listed(&b.hosts, &host) {
            return false;
        }
        let page = page_url.map(|p| p.as_str().to_string()).unwrap_or_default();
        let c = b.counts.entry(id).or_insert_with(|| (page.clone(), 0));
        if c.0 != page {
            *c = (page, 0);
        }
        c.1 += 1;
        if c.1 == 1 || c.1.is_power_of_two() {
            crate::say(&format!("blocker: {} blocked on {page_host} ({} so far)", host, c.1));
        }
        true
    })
}

/// How many were blocked on the tab's page now
pub fn count(id: u64, page_url: &str) -> usize {
    B.with(|b| b.borrow().as_ref().and_then(|b| b.counts.get(&id)).filter(|c| c.0 == page_url).map(|c| c.1).unwrap_or(0))
}

pub fn is_on() -> bool {
    B.with(|b| b.borrow().as_ref().map(|b| b.on).unwrap_or(false))
}

/// Whether the user let a site's ads through
pub fn site_allowed(site: &str) -> bool {
    B.with(|b| b.borrow().as_ref().map(|b| b.allowed.contains(site)).unwrap_or(false))
}

/// Let a site's ads through, or block them again (kept in ads-allowed.txt)
pub fn allow_site(site: &str, allow: bool) {
    B.with(|b| {
        let mut b = b.borrow_mut();
        let Some(b) = b.as_mut() else { return };
        if allow {
            b.allowed.insert(site.to_string());
        } else {
            b.allowed.remove(site);
        }
        let mut v: Vec<&String> = b.allowed.iter().collect();
        v.sort();
        let text: String = v.iter().map(|s| format!("{s}\n")).collect();
        let _ = std::fs::write(allowed_path(), text);
    });
}
