//! The ad and tracker blocker: Brave's open-source engine with public lists.
//!
//! Lists are built into the app, so it protects from the first second, and
//! newer copies are fetched from their official addresses every few days.

use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::resources::{PermissionMask, Resource};
use adblock::Engine;
use base64::prelude::{Engine as _, BASE64_STANDARD};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};

const MAX_AGE: Duration = Duration::from_secs(4 * 24 * 60 * 60);
const MAX_LIST: u64 = 30 * 1024 * 1024;

struct List {
    file: &'static str,
    url: &'static str,
    built_in: &'static str,
    /// uBlock's own lists may use scripts that others may not.
    trusted: bool,
}

macro_rules! list {
    ($file:literal, $url:literal, $trusted:literal) => {
        List { file: $file, url: $url, built_in: include_str!(concat!("../blocklists/", $file)), trusted: $trusted }
    };
}

static LISTS: [List; 6] = [
    list!("easylist.txt", "https://ublockorigin.github.io/uAssets/thirdparties/easylist.txt", false),
    list!("easyprivacy.txt", "https://ublockorigin.github.io/uAssets/thirdparties/easyprivacy.txt", false),
    list!("ublock-filters.txt", "https://ublockorigin.github.io/uAssets/filters/filters.min.txt", true),
    list!("ublock-privacy.txt", "https://ublockorigin.github.io/uAssets/filters/privacy.min.txt", true),
    list!("ublock-unbreak.txt", "https://ublockorigin.github.io/uAssets/filters/unbreak.min.txt", true),
    list!("ublock-quick-fixes.txt", "https://ublockorigin.github.io/uAssets/filters/quick-fixes.min.txt", true),
];

static RESOURCES: &str = include_str!("../blocklists/resources.json");

#[derive(Debug, PartialEq)]
pub enum Verdict {
    Allow,
    Block,
    /// Give this harmless stand-in instead, because the page breaks without it.
    Replace { mime: String, body: Vec<u8> },
}

/// What to hide on one page.
#[derive(Default, Clone)]
pub struct PagePlan {
    /// Runs before the page's own scripts.
    pub script: String,
    /// Whether rules for all sites apply here, and which of them do not.
    pub generic: bool,
    pub exceptions: HashSet<String>,
}

pub struct Shield {
    folder: PathBuf,
    engine: RwLock<Option<Arc<Engine>>>,
    updating: Mutex<()>,
}

impl Shield {
    pub fn new(folder: PathBuf) -> Shield {
        Shield { folder, engine: RwLock::new(None), updating: Mutex::new(()) }
    }

    fn engine(&self) -> Option<Arc<Engine>> {
        self.engine.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn is_ready(&self) -> bool {
        self.engine().is_some()
    }

    /// Reads the lists and builds the engine. Takes about a second.
    pub fn load(&self) {
        let mut set = FilterSet::new(false);
        for list in &LISTS {
            let permissions = PermissionMask::from_bits(list.trusted as u8);
            let options = ParseOptions { permissions, ..Default::default() };
            let text = fs::read_to_string(self.folder.join(list.file))
                .ok()
                .filter(|text| is_sound(text, list))
                .unwrap_or_else(|| list.built_in.to_owned());
            set.add_filter_list(text, options);
        }
        let mut engine = Engine::new_with_filter_set(set);
        let resources: Vec<Resource> = serde_json::from_str(RESOURCES).unwrap_or_default();
        engine.use_resources(resources);
        *self.engine.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(engine));
    }

    /// When the lists were last fetched, or none while the built-in ones are used.
    pub fn updated(&self) -> Option<SystemTime> {
        LISTS.iter().map(|l| fs::metadata(self.folder.join(l.file)).ok()?.modified().ok()).min()?
    }

    pub fn is_stale(&self) -> bool {
        self.updated().is_none_or(|t| t.elapsed().is_ok_and(|age| age > MAX_AGE))
    }

    /// Fetches all lists. A list that fails or looks wrong keeps its old copy.
    pub fn update(&self) -> Result<(), String> {
        let asked = SystemTime::now();
        let _one_at_a_time = self.updating.lock().unwrap_or_else(|e| e.into_inner());
        // Another update may have finished while this one was waiting
        if self.updated().is_some_and(|t| t > asked) {
            return Ok(());
        }
        fs::create_dir_all(&self.folder).map_err(|e| format!("Could not save the blocklists: {e}"))?;
        let results: Vec<_> = std::thread::scope(|scope| {
            let jobs: Vec<_> = LISTS.iter().map(|list| scope.spawn(|| self.fetch(list))).collect();
            jobs.into_iter().map(|job| job.join().unwrap_or_else(|_| Err("it crashed".into()))).collect()
        });
        self.load();
        let failed: Vec<_> = results.iter().filter_map(|r| r.as_ref().err()).collect();
        match failed.first() {
            None => Ok(()),
            Some(why) => Err(format!(
                "{} of {} blocklists could not be updated. The older copies are still used. ({why})",
                failed.len(),
                LISTS.len()
            )),
        }
    }

    fn fetch(&self, list: &List) -> Result<(), String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(120)))
            // Moves on to the server's next address if one does not answer
            .timeout_connect(Some(Duration::from_secs(8)))
            .https_only(true)
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .provider(ureq::tls::TlsProvider::NativeTls)
                    // The certificates that Windows itself trusts
                    .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                    .build(),
            )
            .build()
            .into();
        let mut answer = agent.get(list.url).call().map_err(|e| e.to_string())?;
        let mut text = String::new();
        answer.body_mut().as_reader().take(MAX_LIST).read_to_string(&mut text).map_err(|e| e.to_string())?;
        if !is_sound(&text, list) {
            return Err("the new list looks damaged".into());
        }
        let temp = self.folder.join(format!("{}.partial", list.file));
        fs::write(&temp, text).and_then(|_| fs::rename(&temp, self.folder.join(list.file))).map_err(|e| e.to_string())
    }

    /// Decides about one request made by a page. `kind` is a word from the
    /// blocklist language, such as "script" or "image".
    pub fn check(&self, url: &str, page: &str, kind: &str, method: &str) -> Verdict {
        let Some(engine) = self.engine() else { return Verdict::Allow };
        let Ok(request) = Request::new(url, page, kind, method) else { return Verdict::Allow };
        let result = engine.check_network_request(&request);
        if !result.should_block() {
            return Verdict::Allow;
        }
        result.redirect.as_deref().and_then(stand_in).unwrap_or(Verdict::Block)
    }

    pub fn plan(&self, url: &str) -> PagePlan {
        let Some(engine) = self.engine() else { return PagePlan::default() };
        let found = engine.url_cosmetic_resources(url);
        let host = url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
        let mut hide: Vec<_> = found.hide_selectors.iter().collect();
        hide.sort();
        let actions: Vec<serde_json::Value> =
            found.procedural_actions.iter().filter_map(|a| serde_json::from_str(a).ok()).collect();
        // The page's own files may be shown inside other sites, so the script
        // checks where it is before doing anything.
        let script = format!(
            "(()=>{{if(location.hostname!=={})return;\n({})({},{});\ntry{{const scriptletGlobals={{}};\n{}\n}}catch{{}}}})()",
            serde_json::json!(host),
            include_str!("hide.js").trim_end().trim_end_matches(';'),
            serde_json::json!(hide),
            serde_json::json!(actions),
            found.injected_script,
        );
        PagePlan { script, generic: !found.generichide, exceptions: found.exceptions }
    }

    /// Rules for all sites that match names actually used on the page.
    pub fn hide_by_names(&self, classes: &[String], ids: &[String], plan: &PagePlan) -> Option<String> {
        if !plan.generic {
            return None;
        }
        let found = self.engine()?.hidden_class_id_selectors(classes, ids, &plan.exceptions);
        (!found.is_empty()).then(|| {
            format!("({})({},[])", include_str!("hide.js").trim_end().trim_end_matches(';'), serde_json::json!(found))
        })
    }
}

/// Guards against an error page or a cut-off download replacing a good list.
fn is_sound(text: &str, list: &List) -> bool {
    text.len() * 2 > list.built_in.len() && !text.trim_start().starts_with('<')
}

/// Unpacks "data:text/css;base64,…".
fn stand_in(data: &str) -> Option<Verdict> {
    let (mime, body) = data.strip_prefix("data:")?.split_once(";base64,")?;
    Some(Verdict::Replace { mime: mime.to_owned(), body: BASE64_STANDARD.decode(body).ok()? })
}

/// The folder for lists. They are public, so nothing private is in it.
pub fn folder(base: &Path) -> PathBuf {
    base.join("blocklists")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;

    static SHIELD: LazyLock<Shield> = LazyLock::new(|| {
        let shield = Shield::new(PathBuf::from("no such folder"));
        shield.load();
        shield
    });

    fn blocked(url: &str, page: &str, kind: &str) -> bool {
        SHIELD.check(url, page, kind, "GET") != Verdict::Allow
    }

    #[test]
    fn blocks_ads_and_trackers_but_not_content() {
        let news = "https://www.example-news.com/story";
        for (url, kind) in [
            ("https://securepubads.g.doubleclick.net/tag/js/gpt.js", "script"),
            ("https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js", "script"),
            ("https://www.google-analytics.com/analytics.js", "script"),
            ("https://connect.facebook.net/en_US/fbevents.js", "script"),
            ("https://static.criteo.net/js/ld/ld.js", "script"),
        ] {
            assert!(blocked(url, news, kind), "{url}");
        }
        for (url, page, kind) in [
            ("https://www.example-news.com/main.js", news, "script"),
            ("https://upload.wikimedia.org/a.png", "https://en.wikipedia.org/wiki/Cat", "image"),
            ("https://i.ytimg.com/vi/x/hq.jpg", "https://www.youtube.com/", "image"),
            ("https://github.githubassets.com/a.js", "https://github.com/", "script"),
            ("https://cdn.jsdelivr.net/npm/vue", news, "script"),
        ] {
            assert!(!blocked(url, page, kind), "{url}");
        }
    }

    #[test]
    fn gives_stand_ins_where_pages_need_them() {
        let answer = SHIELD.check("https://www.google-analytics.com/analytics.js", "https://a.com/", "script", "GET");
        let Verdict::Replace { mime, body } = answer else { panic!("{answer:?}") };
        assert!(mime.contains("javascript") && !body.is_empty());
    }

    #[test]
    fn youtube_gets_its_scripts() {
        let plan = SHIELD.plan("https://www.youtube.com/watch?v=abc");
        assert!(plan.script.contains("adPlacements"));
        // Powerful scripts come only through trusted lists
        assert!(plan.script.contains("trustedReplaceXhrResponse") || plan.script.contains("trusted"));
        assert!(plan.script.starts_with(r#"(()=>{if(location.hostname!=="www.youtube.com")return;"#));
    }

    #[test]
    fn hides_by_name_only_when_used() {
        let plan = SHIELD.plan("https://www.example-news.com/");
        let names = |n: &str| SHIELD.hide_by_names(&[n.to_string()], &[], &plan);
        assert!(names("ad-banner-container").is_some() || names("adsbygoogle").is_some());
        assert!(names("article-text").is_none());
    }

    #[test]
    fn a_bad_download_never_replaces_a_list() {
        let list = &LISTS[0];
        assert!(is_sound(list.built_in, list));
        for bad in ["", "! Title: cut off", "<html>Not found</html>"] {
            assert!(!is_sound(bad, list));
        }
        let page = format!("<html>{}</html>", "x".repeat(list.built_in.len()));
        assert!(!is_sound(&page, list));
    }

    #[test]
    fn is_fast_enough() {
        let start = std::time::Instant::now();
        for n in 0..2_000 {
            blocked(&format!("https://cdn{n}.example.org/lib/file{n}.js?x={n}"), "https://a.com/", "script");
        }
        let each = start.elapsed() / 2_000;
        println!("each check: {each:?}");
        assert!(each < Duration::from_millis(1), "{each:?}");
    }

    #[test]
    #[ignore = "uses the internet"]
    fn updates_from_the_internet() {
        let dir = tempfile::tempdir().unwrap();
        let shield = Shield::new(dir.path().join("lists"));
        assert!(shield.is_stale());
        shield.update().unwrap();
        assert!(!shield.is_stale() && shield.is_ready());
    }
}
