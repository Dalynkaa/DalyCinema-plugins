//! Источник раздач DalyCinema для RuTracker (`rutracker.org` и зеркала).
use std::collections::HashSet;

use dalycinema_plugin::*;

const DEFAULT_MIRROR: &str = "rutracker.org";
const MIRRORS: [&str; 3] = ["rutracker.org", "rutracker.net", "rutracker.nl"];
const DEFAULT_MAX_VARIANTS: usize = 3;
const MAX_ALLOWED_VARIANTS: usize = 8;
const MAX_SEARCH_PAGES: u32 = 3;
const MAX_SEARCH_REQUESTS: usize = 40;
const PAGE_SIZE: usize = 50;
const CAPTCHA_SELECTOR: &str = "input[name='cap_sid'], input[name^='cap_code'], img[src*='captcha'], \
    iframe[src*='captcha'], .cf-turnstile, [data-sitekey], script[src*='challenges.cloudflare.com']";

struct RuTracker;

impl Plugin for RuTracker {
    fn about() -> About {
        About::new("rutracker", "RuTracker", env!("CARGO_PKG_VERSION"))
            .description(
                "Поиск раздач на RuTracker по названию, озвучке и годам, чтение дорожек и субтитров со страницы темы \
                 и загрузка .torrent-файлов или magnet-ссылок",
            )
            .icon(include_bytes!("icon.svg"))
            .categories(&["Раздачи"])
            .changelog(
                "**2.1.0** — договор 4: потоковая выдача `found`, чтение до 3 страниц поиска, \
                 распознавание изменившейся вёрстки и проверок Cloudflare Turnstile.\n\n\
                 **2.0.0** — переход на договор 3:\n\
                 - личный вход для каждого пользователя в «Настройки → Плагины» (логин и пароль или файл cookies.txt / строка Cookie из браузера);\n\
                 - персональные настройки сортировки, разделов, фильтра видео и способа скачивания;\n\
                 - чтение сведений со страницы раздачи (`inspect`: разрешение, языки аудио и субтитров, студии озвучки);\n\
                 - **важно после обновления:** прежние поля входа не переносятся — администратору нужно один раз заново подключить общий аккаунт.\n\n\
                 **1.1.0** — значок, проверка настроек по полям, параллельный поиск `fetch_all` и список разделов.\n\n\
                 **1.0.0** — первый выпуск.",
            )
            .readme(include_str!("../README.md"))
            .author("dalynkaa")
            .homepage("https://rutracker.org/")
            .source("https://github.com/Dalynkaa/DalyCinema-plugins")
            .provides(&[Can::Indexer])
            .hosts(&["rutracker.org", "*.rutracker.org", "rutracker.net", "*.rutracker.net", "rutracker.nl", "*.rutracker.nl"])
            .login(Login::password())
            .login(Login::cookie().note(
                "Войдите на RuTracker в браузере и выгрузите файл cookies.txt расширением \
                 (для зеркал net/nl нужен именно файл; строка Cookie подходит только для rutracker.org). \
                 При проверке Cloudflare укажите User-Agent браузера.",
            ))
            .setting(
                Setting::choice(
                    "mirror",
                    "Зеркало",
                    &[("rutracker.org", "rutracker.org"), ("rutracker.net", "rutracker.net"), ("rutracker.nl", "rutracker.nl")],
                )
                .group("Подключение")
                .default("rutracker.org")
                .note("Для строки Cookie используется первое зеркало (rutracker.org); для другого зеркала загрузите файл cookies.txt"),
            )
            .setting(
                Setting::choice(
                    "sort",
                    "Сортировка выдачи",
                    &[("seeders", "По сидам"), ("date", "По дате"), ("size", "По размеру"), ("downloads", "По скачиваниям")],
                )
                .group("Поиск")
                .default("seeders")
                .personal(),
            )
            .setting(
                Setting::switch("only_open", "Только открытые раздачи")
                    .group("Поиск")
                    .default(true)
                    .note("Скрывает закрытые, поглощённые и неполные раздачи")
                    .personal(),
            )
            .setting(
                Setting::switch("filter_video", "Скрывать невидеоразделы (музыка, книги, игры)")
                    .group("Поиск")
                    .default(true)
                    .note("Работает, когда список номеров разделов пустой")
                    .personal(),
            )
            .setting(
                Setting::list("forums", "Номера разделов (необязательно)")
                    .group("Фильтры и скачивание")
                    .note("По одному номеру форума в строке (например 252 — Фильмы HD, 189 — Зарубежные сериалы); пусто — искать везде")
                    .personal(),
            )
            .setting(
                Setting::number("max_variants", "Максимум вариантов запроса")
                    .group("Фильтры и скачивание")
                    .between(1.0, MAX_ALLOWED_VARIANTS as f64)
                    .step(1.0)
                    .default(DEFAULT_MAX_VARIANTS as f64)
                    .note("Сколько формулировок из запроса проверять параллельно за один поиск")
                    .personal(),
            )
            .setting(
                Setting::choice(
                    "download",
                    "Способ загрузки раздачи",
                    &[("torrent", "Файл .torrent (magnet как запасной)"), ("magnet", "Magnet-ссылка (быстрее)")],
                )
                .group("Фильтры и скачивание")
                .default("torrent")
                .personal(),
            )
    }

    fn check_settings() -> Result<()> {
        validate_settings()?;
        let cfg = Config::load()?;
        let page = fetch(cfg.url("index.php")).send()?.ok()?;
        if has_captcha(&page)? || is_login_page(&page)? || !is_logged_in(&page)? {
            return Err(Error::login());
        }
        Ok(())
    }

    fn login() -> Result<()> {
        let cfg = Config::load()?;
        let me = account()?;
        if me.login.trim().is_empty() || me.password.is_empty() {
            return fail("Укажите логин и пароль от RuTracker");
        }

        let login_url = cfg.url("login.php");
        let resp = post(&login_url)
            .header("Referer", cfg.url("index.php"))
            .charset("windows-1251")
            .form(&[("login_username", me.login.trim()), ("login_password", me.password.as_str()), ("login", "Вход")])
            .send()?;

        if resp.status == 403 || resp.status == 429 {
            if has_captcha(&resp)? {
                return fail("Сайт просит проверку «вы не робот». Выберите вход по cookie");
            }
            return fail("Сайт отклонил автоматический вход. Выберите вход по cookie");
        }

        let page = resp.ok()?;
        if has_captcha(&page)? {
            return fail("Сайт просит проверку «вы не робот». Выберите вход по cookie");
        }
        if is_logged_in(&page)? {
            return Ok(());
        }
        if let Some(msg) = first_notice(&page)? {
            return fail(format!("Не удалось войти на RuTracker: {msg}"));
        }
        fail("Имя или пароль не подошли")
    }

    fn search(q: Query) -> Result<Vec<Release>> {
        let cfg = Config::load()?;
        let terms = search_variants(&q.words, cfg.max_variants);
        if terms.is_empty() {
            return Self::latest(1);
        }

        let mut turn: Vec<(String, Request)> = terms
            .into_iter()
            .map(|term| {
                let req = build_search_request(&cfg, &term, cfg.sort.code(), 1);
                (term, req)
            })
            .collect();

        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut first_err = None;
        let mut had_ok = false;
        let mut left = MAX_SEARCH_REQUESTS;

        for page_num in 1..=MAX_SEARCH_PAGES {
            turn.truncate(left);
            if turn.is_empty() {
                break;
            }
            left -= turn.len();

            let batch_reqs = std::mem::take(&mut turn);
            let (batch_terms, requests): (Vec<_>, Vec<_>) = batch_reqs.into_iter().unzip();
            let responses = if requests.len() == 1 {
                vec![Ok(requests.into_iter().next().expect("checked len == 1").send()?)]
            } else {
                fetch_all(requests)?
            };

            for (term, item) in batch_terms.into_iter().zip(responses) {
                match item.and_then(|resp| parse_search_page(&cfg, resp, page_num == 1, false)) {
                    Ok(parsed) => {
                        had_ok = true;
                        let mut fresh = Vec::new();
                        for r in parsed.releases {
                            if r.id.as_ref().is_none_or(|id| seen.insert(id.clone())) {
                                fresh.push(r);
                            }
                        }
                        found(&fresh);
                        let got_fresh = !fresh.is_empty();
                        out.extend(fresh);
                        if got_fresh && page_num < MAX_SEARCH_PAGES {
                            if let Some(next_url) = parsed.next_url {
                                turn.push((term, fetch(next_url).header("Referer", cfg.url("tracker.php"))));
                            } else if parsed.raw_rows >= PAGE_SIZE {
                                let req = build_search_request(&cfg, &term, cfg.sort.code(), page_num + 1);
                                turn.push((term, req));
                            }
                        }
                    }
                    Err(e) if e.code == Some(Code::Login) && out.is_empty() => return Err(e),
                    Err(e) => {
                        log(Level::Warn, format_args!("«{term}», страница {page_num}: {e}"));
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                }
            }
        }

        if had_ok {
            Ok(out)
        } else if let Some(err) = first_err {
            Err(err)
        } else {
            Ok(vec![])
        }
    }

    fn latest(page: u32) -> Result<Vec<Release>> {
        let cfg = Config::load()?;
        let page = page.max(1);
        let resp = build_search_request(&cfg, "", SortOrder::Date.code(), page).send()?;
        parse_search_page(&cfg, resp, page == 1, true).map(|p| p.releases)
    }

    fn resolve(r: Release) -> Result<Link> {
        let cfg = Config::load()?;
        let topic_id = extract_release_topic_id(&r).or_fail("у раздачи не указан номер темы")?;
        match cfg.download {
            DownloadMode::Magnet => resolve_magnet(&cfg, &topic_id, &r.title),
            DownloadMode::Torrent => resolve_torrent(&cfg, &topic_id, &r.title),
        }
    }

    fn inspect(r: Release) -> Result<Contents> {
        let cfg = Config::load()?;
        let topic_id = extract_release_topic_id(&r).or_fail("у раздачи не указан номер темы")?;
        let topic_url = cfg.url(&format!("viewtopic.php?t={topic_id}"));
        let page = fetch(&topic_url).header("Referer", cfg.url("tracker.php")).send()?.ok()?;

        if has_captcha(&page)? || is_login_page(&page)? {
            return Err(Error::login());
        }

        let html = page.text();
        Ok(parse_topic_contents(&html))
    }
}

export_plugin!(RuTracker);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SortOrder {
    Seeders,
    Date,
    Size,
    Downloads,
}

impl SortOrder {
    fn from_setting(raw: &str) -> Self {
        match raw.trim() {
            "date" => Self::Date,
            "size" => Self::Size,
            "downloads" => Self::Downloads,
            _ => Self::Seeders,
        }
    }

    fn code(self) -> &'static str {
        match self {
            Self::Seeders => "10",
            Self::Date => "1",
            Self::Size => "7",
            Self::Downloads => "4",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DownloadMode {
    Torrent,
    Magnet,
}

impl DownloadMode {
    fn from_setting(raw: &str) -> Self {
        match raw.trim() {
            "magnet" => Self::Magnet,
            _ => Self::Torrent,
        }
    }
}

#[derive(Clone, Debug)]
struct Config {
    mirror: String,
    sort: SortOrder,
    only_open: bool,
    filter_video: bool,
    download: DownloadMode,
    forums: Vec<String>,
    max_variants: usize,
}

impl Config {
    fn load() -> Result<Self> {
        let raw_mirror: String = setting("mirror")?.unwrap_or_else(|| DEFAULT_MIRROR.into());
        let mirror = MIRRORS.iter().copied().find(|m| *m == raw_mirror.trim()).unwrap_or(DEFAULT_MIRROR).to_string();
        let sort = SortOrder::from_setting(&setting::<String>("sort")?.unwrap_or_default());
        let only_open = setting::<bool>("only_open")?.unwrap_or(true);
        let filter_video = setting::<bool>("filter_video")?.unwrap_or(true);
        let download = DownloadMode::from_setting(&setting::<String>("download")?.unwrap_or_default());
        let forums = parse_forums_value(setting::<Value>("forums")?.as_ref());
        let max_variants = setting::<f64>("max_variants")?
            .map(|n| n.round().clamp(1.0, MAX_ALLOWED_VARIANTS as f64) as usize)
            .unwrap_or(DEFAULT_MAX_VARIANTS);

        Ok(Self { mirror, sort, only_open, filter_video, download, forums, max_variants })
    }

    fn url(&self, path: &str) -> String {
        format!("https://{}/forum/{}", self.mirror, path.trim_start_matches('/'))
    }
}

fn validate_settings() -> Result<()> {
    if let Some(mirror) = setting::<String>("mirror")? {
        let m = mirror.trim();
        if !m.is_empty() && !MIRRORS.contains(&m) {
            return Err(Error::at("mirror", "выберите одно из доступных зеркал RuTracker"));
        }
    }
    if let Some(raw) = setting::<Value>("forums")? {
        validate_forums(&raw)?;
    }
    if let Some(n) = setting::<f64>("max_variants")?
        && (!n.is_finite() || n < 1.0 || n > MAX_ALLOWED_VARIANTS as f64)
    {
        return Err(Error::at("max_variants", format!("укажите число от 1 до {MAX_ALLOWED_VARIANTS}")));
    }
    Ok(())
}

fn collect_forum_tokens(v: &Value) -> Vec<String> {
    let mut tokens = Vec::new();
    match v {
        Value::Array(arr) => {
            for item in arr {
                if let Some(s) = item.as_str() {
                    tokens.extend(s.split([',', ';', ' ', '\t', '\n', '\r']).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string));
                } else if let Some(n) = item.as_u64() {
                    tokens.push(n.to_string());
                }
            }
        }
        Value::String(s) => {
            tokens.extend(s.split([',', ';', ' ', '\t', '\n', '\r']).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string));
        }
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                tokens.push(u.to_string());
            }
        }
        _ => {}
    }
    tokens
}

fn validate_forums(v: &Value) -> Result<()> {
    for token in collect_forum_tokens(v) {
        if !token.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::at("forums", format!("неверный номер раздела «{token}»: нужны только цифры")));
        }
    }
    Ok(())
}

fn parse_forums_value(v: Option<&Value>) -> Vec<String> {
    let Some(v) = v else { return vec![] };
    collect_forum_tokens(v).into_iter().filter(|t| t.bytes().all(|b| b.is_ascii_digit())).collect()
}

fn has_captcha(page: &Response) -> Result<bool> {
    page.has(CAPTCHA_SELECTOR)
}

fn is_logged_in(page: &Response) -> Result<bool> {
    page.has("#logged-in-username, a[href*='login.php?logout=1'], form[action*='login.php'] input[name='logout']")
}

fn is_login_page(page: &Response) -> Result<bool> {
    if is_logged_in(page)? {
        return Ok(false);
    }
    Ok(page.url.contains("login.php") || page.has("#login-form-full, form[action*='login.php'] input[name='login_password']")?)
}

fn first_notice(page: &Response) -> Result<Option<String>> {
    let rows = page.select("h4.mrg_16, div.mrg_16.bold, td.msg-box, p.msg-box", &[("text", "")])?;
    Ok(rows.into_iter().filter_map(|r| r.get("text")).map(|t| t.trim().to_string()).find(|t| !t.is_empty()))
}

fn search_variants(words: &[String], max_variants: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let limit = max_variants.clamp(1, MAX_ALLOWED_VARIANTS);
    for raw in words {
        let cleaned = sanitize_query(raw);
        if cleaned.is_empty() {
            continue;
        }
        let key = cleaned.to_lowercase();
        if seen.insert(key) {
            out.push(cleaned);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

fn sanitize_query(raw: &str) -> String {
    let stripped: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, ':' | '"' | '\'' | '’' | '(' | ')' | '[' | ']' | '{' | '}' | '/' | '\\' | '|' | '!' | '^' | '$' | '~' | '*' | '?') {
                ' '
            } else {
                c
            }
        })
        .collect();
    stripped.split_whitespace().map(|w| w.trim_start_matches('-')).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

fn build_search_request(cfg: &Config, term: &str, sort_code: &str, page: u32) -> Request {
    let mut tracker_url = cfg.url("tracker.php");
    let offset = page.saturating_sub(1).saturating_mul(50);
    if offset > 0 {
        tracker_url.push_str(&format!("?start={offset}"));
    }

    let mut form: Vec<(&str, &str)> = vec![
        ("prev_new", "0"),
        ("prev_oop", "0"),
        ("o", sort_code),
        ("s", "2"),
        ("tm", "-1"),
        ("oop", if cfg.only_open { "1" } else { "0" }),
        ("pn", ""),
        ("nm", term),
    ];
    if cfg.forums.is_empty() {
        form.push(("f[]", "-1"));
    } else {
        for f in &cfg.forums {
            form.push(("f[]", f.as_str()));
        }
    }

    post(&tracker_url).header("Referer", cfg.url("tracker.php")).charset("windows-1251").form(&form)
}

struct ParsedPage {
    releases: Vec<Release>,
    raw_rows: usize,
    next_url: Option<String>,
}

impl ParsedPage {
    fn empty() -> Self {
        Self { releases: vec![], raw_rows: 0, next_url: None }
    }
}

fn is_empty_results(page: &Response) -> Result<bool> {
    let cells = page.select("#tor-tbl td[colspan], td.msg-box, p.msg-box, h4.mrg_16", &[("text", "")])?;
    Ok(cells.into_iter().filter_map(|r| r.get("text")).any(|t| {
        let lower = t.to_lowercase();
        lower.contains("не найдено") || lower.contains("подходящих тем")
    }))
}

fn extract_next_page_url(page: &Response) -> Result<Option<String>> {
    let links = page.select("a.pg, .pg-jump-menu a", &[("text", ""), ("href", "@href")])?;
    for link in links {
        let text = link.text("text").to_lowercase();
        let href = link.text("href");
        if (href.starts_with("http://") || href.starts_with("https://"))
            && href.contains("start=")
            && (text.contains("след") || text.contains('»'))
        {
            return Ok(Some(href));
        }
    }
    Ok(None)
}

fn parse_search_page(cfg: &Config, resp: Response, first_page: bool, is_latest: bool) -> Result<ParsedPage> {
    let page = resp.ok()?;

    if has_captcha(&page)? || is_login_page(&page)? {
        return Err(Error::login());
    }
    if !page.has("#tor-tbl")? {
        if !is_logged_in(&page)? {
            return Err(Error::login());
        }
        if !is_latest && is_empty_results(&page)? {
            return Ok(ParsedPage::empty());
        }
        return fail("на странице RuTracker не найдена таблица раздач #tor-tbl — возможно, изменилась вёрстка");
    }

    let rows = page.select(
        "#tor-tbl tr[data-topic_id], #tor-tbl tbody tr.hl-tr, #tor-tbl tr.tCenter",
        &[
            ("topic_id", "@data-topic_id"),
            ("link_id", "a.tLink@data-topic_id"),
            ("title", "a.tLink"),
            ("topic_url", "a.tLink@href"),
            ("forum", "td.f-name-col a"),
            ("dl_url", "a.tr-dl@href"),
            ("size_bytes", "td.tor-size@data-ts_text"),
            ("size_text", "td.tor-size"),
            ("seeders", "b.seedmed"),
            ("seeders_alt", "span.seedmed"),
            ("leechers", "td.leechmed"),
            ("leechers_alt", "span.leechmed"),
            ("published_ts", "td:last-child@data-ts_text"),
            ("published_text", "td:last-child"),
        ],
    )?;

    let raw_rows = rows.len();
    let filter_non_video = cfg.filter_video && cfg.forums.is_empty();
    let releases: Vec<Release> = rows.iter().filter_map(|r| row_to_release(r, filter_non_video)).collect();

    if releases.is_empty() && raw_rows == 0 && first_page {
        if !is_latest && is_empty_results(&page)? {
            return Ok(ParsedPage::empty());
        }
        return fail("на странице RuTracker нет ни раздач, ни сообщения «Не найдено» — возможно, изменилась вёрстка");
    }

    let next_url = extract_next_page_url(&page)?;
    Ok(ParsedPage { releases, raw_rows, next_url })
}

fn row_to_release(r: &Row, filter_non_video: bool) -> Option<Release> {
    let title = r.text("title").split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        return None;
    }
    if filter_non_video
        && let Some(forum) = r.get("forum")
        && is_non_video_forum(&forum)
    {
        return None;
    }

    let topic_id = r
        .get("topic_id")
        .and_then(|s| parse_digits(&s))
        .or_else(|| r.get("link_id").and_then(|s| parse_digits(&s)))
        .or_else(|| r.get("topic_url").and_then(|u| parse_topic_id_from_url(&u)))
        .or_else(|| r.get("dl_url").and_then(|u| parse_topic_id_from_url(&u)))?;

    let size_bytes = r
        .get("size_bytes")
        .and_then(|s| s.trim().parse::<i64>().ok())
        .filter(|n| *n > 0)
        .unwrap_or_else(|| size(&r.text("size_text")));

    let seeders = parse_peer_count(r.get("seeders").or_else(|| r.get("seeders_alt")));
    let leechers = parse_peer_count(r.get("leechers").or_else(|| r.get("leechers_alt")));

    let published = r
        .get("published_ts")
        .and_then(|s| parse_digits(&s))
        .or_else(|| r.get("published_text").and_then(|t| parse_published_text(&t)));

    Some(Release { title, link: None, id: Some(topic_id), size_bytes, seeders, leechers, published, ..Release::default() })
}

fn is_non_video_forum(forum: &str) -> bool {
    let lower = forum.to_lowercase();
    const NON_VIDEO: [&str; 25] = [
        "аудиокниг",
        "книг",
        "журнал",
        "музык",
        "lossless",
        "mp3",
        "flac",
        "ноты",
        "подкаст",
        "радиоспектакл",
        "игр",
        "программ",
        "операционн",
        "софт",
        "мобильн",
        "android",
        "ios",
        "обои",
        "комикс",
        "манга",
        "шрифт",
        "клипарт",
        "3d модел",
        "чертеж",
        "энциклопед",
    ];
    NON_VIDEO.iter().any(|kw| lower.contains(kw))
}

fn parse_digits(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit()) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn parse_peer_count(raw: Option<String>) -> Option<i64> {
    let raw = raw?;
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() { None } else { digits.parse().ok() }
}

fn parse_topic_id_from_url(url: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == "t"
            && let Some(id) = parse_digits(v)
        {
            return Some(id);
        }
    }
    None
}

fn extract_release_topic_id(r: &Release) -> Option<String> {
    r.id.as_deref().and_then(parse_digits).or_else(|| r.link.as_deref().and_then(parse_topic_id_from_url))
}

fn parse_published_text(raw: &str) -> Option<String> {
    for token in raw.split_whitespace() {
        // Иногда в ячейке перед человеческой датой стоит 10-значный Unix timestamp
        if token.len() >= 9 && token.len() <= 13 && token.bytes().all(|b| b.is_ascii_digit()) {
            return Some(token.to_string());
        }
        if let Some(date) = parse_short_date(token) {
            return Some(date);
        }
    }
    None
}

fn parse_short_date(token: &str) -> Option<String> {
    let mut parts = token.trim().split('-');
    let day: u32 = parts.next()?.parse().ok()?;
    let month_raw = parts.next()?;
    let year_raw: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=31).contains(&day) {
        return None;
    }
    let year = if year_raw < 100 { 2000 + year_raw } else { year_raw };
    let month = match month_raw.to_lowercase().as_str() {
        "янв" | "jan" => 1,
        "фев" | "feb" => 2,
        "мар" | "mar" => 3,
        "апр" | "apr" => 4,
        "май" | "мая" | "may" => 5,
        "июн" | "jun" => 6,
        "июл" | "jul" => 7,
        "авг" | "aug" => 8,
        "сен" | "сент" | "sep" => 9,
        "окт" | "oct" => 10,
        "ноя" | "nov" => 11,
        "дек" | "dec" => 12,
        _ => return None,
    };
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

fn resolve_torrent(cfg: &Config, topic_id: &str, title: &str) -> Result<Link> {
    let dl_url = cfg.url(&format!("dl.php?t={topic_id}"));
    let referer = cfg.url(&format!("viewtopic.php?t={topic_id}"));
    let bytes = fetch(&dl_url).header("Referer", &referer).bytes()?;

    if bytes.starts_with(b"d") {
        return Ok(Link::Torrent(bytes));
    }

    let html = String::from_utf8_lossy(&bytes);
    if html_has_captcha(&html) || html_is_login(&html) {
        return Err(Error::login());
    }

    // Иногда dl.php вместо файла отдаёт HTML-предупреждение, но на viewtopic.php есть magnet
    if let Ok(magnet) = resolve_magnet(cfg, topic_id, title) {
        return Ok(magnet);
    }
    fail("RuTracker не отдал файл .torrent для этой раздачи")
}

fn resolve_magnet(cfg: &Config, topic_id: &str, title: &str) -> Result<Link> {
    let topic_url = cfg.url(&format!("viewtopic.php?t={topic_id}"));
    let page = fetch(&topic_url).send()?.ok()?;

    if has_captcha(&page)? || is_login_page(&page)? {
        return Err(Error::login());
    }

    let rows = page.select("a.magnet-link, a[href^='magnet:']", &[("href", "@href")])?;
    if let Some(magnet) = rows.into_iter().filter_map(|r| r.get("href")).find(|h| h.starts_with("magnet:")) {
        return Ok(Link::Magnet(magnet));
    }

    if let Some(hash) = extract_info_hash(&page)? {
        let mut magnet = format!("magnet:?xt=urn:btih:{hash}");
        if !title.trim().is_empty() {
            magnet.push_str(&format!("&dn={}", encode(title.trim())));
        }
        return Ok(Link::Magnet(magnet));
    }

    if !is_logged_in(&page)? {
        return Err(Error::login());
    }
    fail("на странице раздачи не найдена magnet-ссылка")
}

fn extract_info_hash(page: &Response) -> Result<Option<String>> {
    let rows = page.select("#tor-hash, span#tor-hash, a.magnet-link", &[("hash", ""), ("title", "@title"), ("btih", "@data-btih")])?;
    for r in rows {
        for key in ["btih", "hash", "title"] {
            if let Some(val) = r.get(key) {
                let candidate = val.trim();
                if (candidate.len() == 40 && candidate.bytes().all(|b| b.is_ascii_hexdigit()))
                    || (candidate.len() == 32 && candidate.bytes().all(|b| b.is_ascii_alphanumeric()))
                {
                    return Ok(Some(candidate.to_ascii_lowercase()));
                }
            }
        }
    }
    Ok(None)
}

fn html_has_captcha(html: &str) -> bool {
    select(html, CAPTCHA_SELECTOR, &[]).is_ok_and(|rows| !rows.is_empty())
}

fn html_is_login(html: &str) -> bool {
    let logged_in =
        select(html, "#logged-in-username, a[href*='login.php?logout=1'], form[action*='login.php'] input[name='logout']", &[])
            .is_ok_and(|rows| !rows.is_empty());
    if logged_in {
        return false;
    }
    select(html, "#login-form-full, form[action*='login.php'] input[name='login_password']", &[]).is_ok_and(|rows| !rows.is_empty())
}

fn parse_topic_contents(html: &str) -> Contents {
    let body_html = extract_post_body_slice(html);
    let lines = html_to_lines(body_html);

    let mut contents = Contents::default();
    let mut saw_dubbed_translation = false;
    let mut translation_forbids_russian = false;

    for line in &lines {
        if let Some((label, value)) = split_field_line(line) {
            let key = label.to_lowercase();
            if key == "качество" || key == "формат" || key.starts_with("видео") {
                if contents.height.is_none() {
                    contents.height = detect_height(value);
                }
            } else if key.starts_with("перевод") || key.starts_with("озвуч") || key.starts_with("студия") {
                let lower_val = value.to_lowercase();
                if lower_val.contains("оригинальн") && !lower_val.contains("рус") {
                    translation_forbids_russian = true;
                }
                if contains_russian_translation_hint(&lower_val) {
                    saw_dubbed_translation = true;
                }
                for lang in extract_languages(value) {
                    push_unique(&mut contents.langs, lang);
                }
                for studio in extract_studios(value) {
                    push_unique(&mut contents.studios, studio);
                }
            } else if key.starts_with("аудио") || key.starts_with("звук") || key.starts_with("язык озвуч") || key == "язык" {
                for lang in extract_languages(value) {
                    push_unique(&mut contents.langs, lang);
                }
                for studio in extract_studios_from_audio(value) {
                    push_unique(&mut contents.studios, studio);
                }
            } else if key.contains("субтитр") {
                let lower_val = value.to_lowercase();
                if !is_negative_value(&lower_val) {
                    for lang in extract_languages(value) {
                        push_unique(&mut contents.subs, lang);
                    }
                }
            }
        }
    }

    if saw_dubbed_translation && !translation_forbids_russian && !contents.langs.iter().any(|l| l == "Русский") {
        contents.langs.insert(0, "Русский".to_string());
    }

    contents
}

fn extract_post_body_slice(html: &str) -> &str {
    let lower = html.to_ascii_lowercase();
    let Some(marker) = lower.find("class=\"post_body\"").or_else(|| lower.find("class='post_body'")) else {
        return html;
    };
    let rest = &html[marker..];
    let start = rest.find('>').map(|i| i + 1).unwrap_or(0);
    let body = &rest[start..];
    let end = ["<!--/post_body-->", "class=\"signature\"", "class=\"poster_btn\"", "id=\"post-links\""]
        .iter()
        .filter_map(|stop| body.find(stop))
        .min()
        .unwrap_or_else(|| body.len().min(64 * 1024));
    &body[..end]
}

fn html_to_lines(html: &str) -> Vec<String> {
    let mut with_breaks = String::with_capacity(html.len());
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let tail = &html[i..];
            if starts_with_ignore_ascii_case(tail, "<br")
                || starts_with_ignore_ascii_case(tail, "<span class=\"post-br\"")
                || starts_with_ignore_ascii_case(tail, "<span class='post-br'")
                || starts_with_ignore_ascii_case(tail, "</p")
                || starts_with_ignore_ascii_case(tail, "</div")
                || starts_with_ignore_ascii_case(tail, "</li")
                || starts_with_ignore_ascii_case(tail, "</tr")
                || starts_with_ignore_ascii_case(tail, "</h")
            {
                with_breaks.push('\n');
            }
            if let Some(rel_end) = tail.find('>') {
                i += rel_end + 1;
                continue;
            }
        }
        let ch = html[i..].chars().next().unwrap_or(' ');
        with_breaks.push(ch);
        i += ch.len_utf8();
    }

    decode_entities(&with_breaks)
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect()
}

fn starts_with_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    haystack.get(..needle.len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case(needle))
}

fn decode_entities(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp..];
        if let Some(semi) = after.find(';')
            && semi <= 10
        {
            let entity = &after[1..semi];
            let decoded = match entity {
                "nbsp" => Some(' '),
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" | "#039" => Some('\''),
                "mdash" => Some('—'),
                "ndash" => Some('–'),
                "laquo" => Some('«'),
                "raquo" => Some('»'),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => entity[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &rest[amp + 1..];
    }
    out.push_str(rest);
    out
}

fn split_field_line(line: &str) -> Option<(&str, &str)> {
    let (raw_key, raw_val) = line.split_once(':')?;
    let key = raw_key.trim();
    let val = raw_val.trim();
    if key.is_empty() || key.chars().count() > 40 || val.is_empty() {
        return None;
    }
    Some((key, val))
}

fn detect_height(raw: &str) -> Option<i32> {
    let lower = raw.to_lowercase();
    for (needle, h) in [("2160p", 2160), ("1080p", 1080), ("1080i", 1080), ("720p", 720), ("576p", 576), ("480p", 480)] {
        if lower.contains(needle) {
            return Some(h);
        }
    }

    let normalized = lower.replace(['×', 'х'], "x");
    for token in normalized.split(|c: char| !c.is_ascii_alphanumeric() && c != 'x') {
        if let Some((w_raw, h_raw)) = token.split_once('x')
            && let (Ok(w), Ok(h)) = (w_raw.parse::<i32>(), h_raw.parse::<i32>())
            && (320..=7680).contains(&w)
            && (240..=4320).contains(&h)
        {
            return Some(match w {
                3800.. => 2160,
                1800.. => 1080,
                1200.. => 720,
                _ => h,
            });
        }
    }

    if lower.contains("4k") || lower.contains("uhd") {
        return Some(2160);
    }
    None
}

fn is_negative_value(lower: &str) -> bool {
    let trimmed = lower.trim_matches(|c: char| !c.is_alphanumeric());
    matches!(trimmed, "нет" | "отсутствуют" | "отсутствует" | "без субтитров" | "none" | "no")
}

fn contains_russian_translation_hint(lower: &str) -> bool {
    const HINTS: [&str; 9] =
        ["дублирован", "дубляж", "закадров", "многоголос", "двухголос", "одноголос", "профессиональн", "любительск", "авторск"];
    HINTS.iter().any(|h| lower.contains(h))
}

fn extract_languages(raw: &str) -> Vec<String> {
    const LANGS: [(&str, &[&str]); 12] = [
        ("Русский", &["русск", "russian", "rus", "ru"]),
        ("Английский", &["английск", "english", "eng", "en"]),
        ("Японский", &["японск", "japanese", "jpn", "jap", "jp", "ja"]),
        ("Украинский", &["украинск", "ukrainian", "ukr", "ua", "uk"]),
        ("Корейский", &["корейск", "korean", "kor", "ko"]),
        ("Китайский", &["китайск", "chinese", "chi", "zho", "zh"]),
        ("Французский", &["французск", "french", "fre", "fra", "fr"]),
        ("Немецкий", &["немецк", "german", "ger", "deu", "de"]),
        ("Испанский", &["испанск", "spanish", "spa", "es"]),
        ("Итальянский", &["итальянск", "italian", "ita", "it"]),
        ("Польский", &["польск", "polish", "pol", "pl"]),
        ("Турецкий", &["турецк", "turkish", "tur", "tr"]),
    ];

    let lower = raw.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();

    let mut out = Vec::new();
    for (canonical, aliases) in LANGS {
        let matched = aliases.iter().any(|alias| {
            if alias.chars().count() <= 3 {
                words.contains(alias)
            } else {
                words.iter().any(|w| w.starts_with(alias))
            }
        });
        if matched {
            push_unique(&mut out, canonical.to_string());
        }
    }
    out
}

fn extract_studios(raw: &str) -> Vec<String> {
    let mut out = Vec::new();

    // Сначала забираем названия студий из квадратных и круглых скобок: [HDRezka Studio, Red Head Sound] или (Невафильм)
    for group in extract_bracket_groups(raw) {
        collect_studio_tokens(group, &mut out);
    }

    // Если после скобок/до них тоже есть имена студий, проверяем очищенный остаток
    let stripped = strip_bracket_groups(raw);
    collect_studio_tokens(&stripped, &mut out);
    out
}

fn extract_studios_from_audio(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for group in extract_bracket_groups(raw) {
        if looks_like_tech_group(group) {
            continue;
        }
        collect_studio_tokens(group, &mut out);
    }
    out
}

fn extract_bracket_groups(raw: &str) -> Vec<&str> {
    let mut groups = Vec::new();
    for (open, close) in [('[', ']'), ('(', ')')] {
        let mut idx = 0;
        while let Some(rel_start) = raw[idx..].find(open) {
            let start = idx + rel_start + open.len_utf8();
            let Some(rel_end) = raw[start..].find(close) else { break };
            let end = start + rel_end;
            groups.push(raw[start..end].trim());
            idx = end + close.len_utf8();
        }
    }
    groups
}

fn strip_bracket_groups(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut depth_paren = 0usize;
    let mut depth_bracket = 0usize;
    for ch in raw.chars() {
        match ch {
            '(' => depth_paren += 1,
            ')' => depth_paren = depth_paren.saturating_sub(1),
            '[' => depth_bracket += 1,
            ']' => depth_bracket = depth_bracket.saturating_sub(1),
            _ if depth_paren == 0 && depth_bracket == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn looks_like_tech_group(group: &str) -> bool {
    let lower = group.to_lowercase();
    ["kbps", "кбит", "khz", "кгц", " ch", "ac3", "dts", "aac", "eac3", "truehd", "flac", "mp3"]
        .iter()
        .any(|kw| lower.contains(kw))
}

fn collect_studio_tokens(raw: &str, out: &mut Vec<String>) {
    for part in raw.split([',', '/', ';', '+']) {
        let trimmed = part.trim().trim_matches(|c: char| matches!(c, '—' | '–' | '-' | '.' | ':')).trim();
        if trimmed.is_empty() || trimmed.chars().count() < 2 {
            continue;
        }
        let lower = trimmed.to_lowercase();
        if is_generic_studio_token(&lower) || is_language_only_token(&lower) {
            continue;
        }
        push_unique(out, trimmed.to_string());
    }
}

fn is_generic_studio_token(lower: &str) -> bool {
    const GENERIC: [&str; 21] = [
        "дублированный",
        "дубляж",
        "полное дублирование",
        "многоголосый",
        "многоголосый закадровый",
        "профессиональный",
        "двухголосый",
        "двухголосый закадровый",
        "одноголосый",
        "одноголосый закадровый",
        "любительский",
        "авторский",
        "закадровый",
        "оригинал",
        "оригинальный",
        "оригинальная дорожка",
        "отсутствует",
        "не требуется",
        "без перевода",
        "субтитры",
        "неизвестно",
    ];
    let exact_skip = ["см.", "да", "нет", "mvo", "dvo", "vo", "avt", "dub", "orig", "sub", "subs"];
    GENERIC.contains(&lower)
        || exact_skip.contains(&lower)
        || lower.starts_with("многоголос")
        || lower.starts_with("двухголос")
        || lower.starts_with("одноголос")
        || lower.starts_with("профессиональн")
        || lower.starts_with("любительск")
        || lower.starts_with("дублирован")
        || lower.starts_with("оригинальн")
        || lower.starts_with("отсутств")
        || lower.starts_with("не требует")
}

fn is_language_only_token(lower: &str) -> bool {
    matches!(
        lower,
        "русский" | "английский" | "японский" | "украинский" | "корейский" | "китайский" | "французский" | "немецкий" | "испанский" | "итальянский"
    )
}

fn push_unique(list: &mut Vec<String>, item: String) {
    if !list.iter().any(|existing| existing.eq_ignore_ascii_case(&item)) {
        list.push(item);
    }
}

#[cfg(test)]
mod tests {
    use dalycinema_plugin::{
        glue,
        testing::Host,
        wire::{self, Call},
    };

    use super::*;

    const SAMPLE_SEARCH_HTML: &str = r#"
    <html><body>
      <div id="logged-in-username">anna</div>
      <table id="tor-tbl">
        <tbody>
          <tr class="tCenter hl-tr" data-topic_id="6543210">
            <td class="row1 t-ico"></td>
            <td class="row1 f-name-col"><a href="tracker.php?f=252">Фильмы HD 1080p</a></td>
            <td class="row4 med tLeft t-title-col">
              <div class="t-title"><a class="med tLink" data-topic_id="6543210" href="viewtopic.php?t=6543210">Северный ветер / North Wind (2024) BDRip 1080p</a></div>
            </td>
            <td class="row4 small nowrap tor-size" data-ts_text="5368709120">
              <a class="small tr-dl dl-stub" href="dl.php?t=6543210">5.00&nbsp;GB ↓</a>
            </td>
            <td class="row4 nowrap" data-ts_text="48"><b class="seedmed">48</b></td>
            <td class="row4 leechmed" title="Личи"><b>3</b></td>
            <td class="row4 small nowrap" data-ts_text="1734739200"><p>21-Дек-24</p></td>
          </tr>
          <tr class="tCenter hl-tr" data-topic_id="6543211">
            <td class="row1 f-name-col"><a href="tracker.php?f=2389">Аудиокниги</a></td>
            <td class="row4 med tLeft t-title-col">
              <a class="med tLink" data-topic_id="6543211" href="viewtopic.php?t=6543211">Северный ветер [аудиокнига]</a>
            </td>
            <td class="row4 small nowrap tor-size"><a class="tr-dl" href="dl.php?t=6543211">700 MB ↓</a></td>
            <td class="row4 nowrap"><span class="seedmed">12</span></td>
            <td class="row4 leechmed">1</td>
            <td class="row4 small nowrap"><p>5-Янв-25</p></td>
          </tr>
          <tr class="tCenter hl-tr">
            <td class="row1 f-name-col"><a href="tracker.php?f=189">Зарубежные сериалы</a></td>
            <td class="row4 med tLeft t-title-col">
              <a class="med tLink" href="viewtopic.php?t=777888">Северный ветер (Сезон 1) WEB-DL</a>
            </td>
            <td class="row4 small nowrap tor-size"><a class="tr-dl" href="dl.php?t=777888">2.5 GB ↓</a></td>
            <td class="row4 nowrap"><b class="seedmed">1 204</b></td>
            <td class="row4 leechmed">19</td>
            <td class="row4 small nowrap"><p>5-Янв-25</p></td>
          </tr>
        </tbody>
      </table>
    </body></html>
    "#;

    const SECOND_SEARCH_HTML: &str = r#"
    <html><body>
      <div id="logged-in-username">anna</div>
      <table id="tor-tbl">
        <tbody>
          <tr class="tCenter hl-tr" data-topic_id="6543210">
            <td class="row1 f-name-col"><a href="tracker.php?f=252">Фильмы HD 1080p</a></td>
            <td class="row4 med tLeft t-title-col">
              <a class="med tLink" data-topic_id="6543210" href="viewtopic.php?t=6543210">Северный ветер / North Wind (2024) BDRip 1080p</a>
            </td>
            <td class="row4 small nowrap tor-size" data-ts_text="5368709120"><a class="tr-dl" href="dl.php?t=6543210">5 GB ↓</a></td>
            <td class="row4 nowrap"><b class="seedmed">48</b></td>
            <td class="row4 leechmed">3</td>
            <td class="row4 small nowrap" data-ts_text="1734739200"><p>21-Дек-24</p></td>
          </tr>
          <tr class="tCenter hl-tr" data-topic_id="999111">
            <td class="row1 f-name-col"><a href="tracker.php?f=313">Зарубежное кино</a></td>
            <td class="row4 med tLeft t-title-col">
              <a class="med tLink" data-topic_id="999111" href="viewtopic.php?t=999111">North Wind (2024) UHD Remux</a>
            </td>
            <td class="row4 small nowrap tor-size"><a class="tr-dl" href="dl.php?t=999111">20 GB ↓</a></td>
            <td class="row4 nowrap"><b class="seedmed">15</b></td>
            <td class="row4 leechmed">2</td>
            <td class="row4 small nowrap"><p>22-Дек-24</p></td>
          </tr>
        </tbody>
      </table>
    </body></html>
    "#;

    const LOGIN_FORM_HTML: &str = r#"
    <html><body>
      <form id="login-form-full" action="/forum/login.php" method="post">
        <input type="text" name="login_username" />
        <input type="password" name="login_password" />
        <input type="submit" name="login" value="Вход" />
      </form>
    </body></html>
    "#;

    const SIGNED_IN_INDEX_HTML: &str = r#"
    <html><body>
      <div id="logged-in-username">anna</div>
      <a href="login.php?logout=1">Выход</a>
    </body></html>
    "#;

    #[test]
    fn about_is_valid() {
        let a = RuTracker::about();
        assert_eq!(a.key, "rutracker");
        assert_eq!(a.version, "2.1.0");
        assert_eq!(a.provides, vec![Can::Indexer]);
        assert!(a.icon.as_deref().is_some_and(|i| i.starts_with("data:image/svg+xml;base64,")));
        assert_eq!(a.categories, vec!["Раздачи"]);
        assert_eq!(a.links.source.as_deref(), Some("https://github.com/Dalynkaa/DalyCinema-plugins"));
        assert!(a.changelog.is_some() && a.readme.is_some());
        assert_eq!(a.hosts.first().map(String::as_str), Some("rutracker.org"));
        assert!(a.hosts.contains(&"*.rutracker.net".to_string()));

        let sign_in = a.sign_in.expect("sign_in must be declared");
        assert!(sign_in.ways.iter().any(|w| w.kind == LoginKind::Password));
        let cookie_way = sign_in.ways.iter().find(|w| w.kind == LoginKind::Cookie).expect("cookie login way");
        let note = cookie_way.note.as_deref().expect("cookie note");
        assert!(note.chars().count() <= 500);
        assert!(!note.chars().any(char::is_control));

        for legacy in ["auth", "username", "password", "cookie", "user_agent"] {
            assert!(!a.settings.iter().any(|s| s.key == legacy), "legacy setting {legacy} must be removed");
        }

        let mirror = a.settings.iter().find(|s| s.key == "mirror").expect("mirror setting");
        assert!(!mirror.personal, "mirror stays admin-configured");

        let max_variants = a.settings.iter().find(|x| x.key == "max_variants").expect("max_variants");
        assert_eq!(max_variants.max, Some(8.0));
        for personal_key in ["sort", "only_open", "filter_video", "forums", "max_variants", "download"] {
            let s = a.settings.iter().find(|x| x.key == personal_key).expect(personal_key);
            assert!(s.personal, "setting {personal_key} must be personal");
        }
    }

    #[test]
    fn check_settings_validates_fields_and_session() {
        let bad_forums = Host::new().setting("forums", json!(["abc"]));
        let err = bad_forums.run(RuTracker::check_settings).unwrap_err();
        assert_eq!(err.field.as_deref(), Some("forums"));

        let bad_variants = Host::new().setting("max_variants", 99);
        let err = bad_variants.run(RuTracker::check_settings).unwrap_err();
        assert_eq!(err.field.as_deref(), Some("max_variants"));

        let bad_mirror = Host::new().setting("mirror", "evil.example");
        let err = bad_mirror.run(RuTracker::check_settings).unwrap_err();
        assert_eq!(err.field.as_deref(), Some("mirror"));

        let guest = Host::new().page("https://rutracker.org/forum/index.php", LOGIN_FORM_HTML);
        let err = guest.run(RuTracker::check_settings).unwrap_err();
        assert_eq!(err, Error::login());

        let ok = Host::new()
            .page("https://rutracker.org/forum/index.php", SIGNED_IN_INDEX_HTML)
            .setting("forums", json!(["252", "189"]));
        assert!(ok.run(RuTracker::check_settings).is_ok());
    }

    #[test]
    fn login_flows() {
        let ok = Host::new()
            .password("анна", "тайна")
            .page("https://rutracker.org/forum/login.php", SIGNED_IN_INDEX_HTML);
        ok.login::<RuTracker>(None).unwrap();
        let asked = ok.asked();
        let form = asked[0].form.as_ref().unwrap();
        assert!(form.contains(&("login_username".into(), "анна".into())));
        assert!(form.contains(&("login_password".into(), "тайна".into())));
        assert!(!asked[0].headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("cookie") || k.eq_ignore_ascii_case("user-agent")));

        let bad_creds = Host::new()
            .password("анна", "не та")
            .page("https://rutracker.org/forum/login.php", LOGIN_FORM_HTML);
        let bad = bad_creds.login::<RuTracker>(None).unwrap_err();
        assert!(bad.text.contains("не подошли"));

        let notice_html = r#"<form id="login-form-full"></form><h4 class="mrg_16">Вы ввели неверное имя или пароль</h4>"#;
        let notice = Host::new()
            .password("анна", "не та")
            .page("https://rutracker.org/forum/login.php", notice_html);
        let err = notice.login::<RuTracker>(None).unwrap_err();
        assert!(err.text.contains("Вы ввели неверное имя или пароль"));

        let captcha_html = r#"<form id="login-form-full"><input name="cap_sid" value="1"/><img src="/captcha/1.png"/></form>"#;
        let captcha = Host::new()
            .password("анна", "тайна")
            .page("https://rutracker.org/forum/login.php", captcha_html);
        let err = captcha.login::<RuTracker>(None).unwrap_err();
        assert!(err.text.contains("вы не робот") && err.text.contains("cookie"));

        let turnstile = Host::new()
            .password("анна", "тайна")
            .page("https://rutracker.org/forum/login.php", r#"<div class="cf-turnstile"></div>"#);
        let err = turnstile.login::<RuTracker>(None).unwrap_err();
        assert!(err.text.contains("вы не робот") && err.text.contains("cookie"));

        let forbidden = Host::new()
            .password("анна", "тайна")
            .answer("https://rutracker.org/forum/login.php", 403, b"challenge");
        let err = forbidden.login::<RuTracker>(None).unwrap_err();
        assert!(err.text.contains("cookie"));
    }

    #[test]
    fn search_parses_table_and_filters_non_video() {
        let host = Host::new()
            .page("https://rutracker.org/forum/tracker.php", SAMPLE_SEARCH_HTML)
            .setting("filter_video", true);
        let q = Query { words: vec!["Северный: (ветер)".into(), "Северный ветер".into()], ..Query::default() };
        let items = host.run(|| RuTracker::search(q)).unwrap();

        assert_eq!(host.asked().len(), 1);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "Северный ветер / North Wind (2024) BDRip 1080p");
        assert_eq!(items[0].id.as_deref(), Some("6543210"));
        assert_eq!(items[0].link, None);
        assert_eq!(items[0].size_bytes, 5_368_709_120);
        assert_eq!(items[0].seeders, Some(48));
        assert_eq!(items[0].leechers, Some(3));
        assert_eq!(items[0].published.as_deref(), Some("1734739200"));

        assert_eq!(items[1].id.as_deref(), Some("777888"));
        assert_eq!(items[1].size_bytes, (2560_i64) << 20);
        assert_eq!(items[1].seeders, Some(1204));
        assert_eq!(items[1].published.as_deref(), Some("2025-01-05"));

        // С выключенным filter_video и выбранными разделами
        let all_host = Host::new()
            .page("https://rutracker.org/forum/tracker.php", SAMPLE_SEARCH_HTML)
            .setting("filter_video", false)
            .setting("forums", json!(["252", "189"]));
        let all = all_host.run(|| RuTracker::search(Query { words: vec!["ветер".into()], ..Query::default() })).unwrap();
        assert_eq!(all.len(), 3);
        let asked = all_host.asked();
        let form = asked[0].form.as_ref().unwrap();
        assert!(form.contains(&("f[]".into(), "252".into())));
        assert!(form.contains(&("f[]".into(), "189".into())));
    }

    #[test]
    fn search_uses_fetch_all_and_deduplicates() {
        let host = Host::new().page("https://rutracker.org/forum/tracker.php", SECOND_SEARCH_HTML);
        let q = Query { words: vec!["Северный ветер".into(), "North Wind".into()], ..Query::default() };
        let items = host.run(|| RuTracker::search(q)).unwrap();
        assert_eq!(host.asked().len(), 2);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id.as_deref(), Some("6543210"));
        assert_eq!(items[1].id.as_deref(), Some("999111"));
    }

    #[test]
    fn search_and_resolve_ask_to_login_when_signed_out() {
        let form_host = Host::new()
            .page("https://rutracker.net/forum/tracker.php", LOGIN_FORM_HTML)
            .setting("mirror", "rutracker.net");
        let err = form_host.run(|| RuTracker::search(Query { words: vec!["маяк".into()], ..Query::default() })).unwrap_err();
        assert_eq!(err, Error::login());

        let captcha_host = Host::new().page(
            "https://rutracker.org/forum/tracker.php",
            r#"<input name="cap_sid" value="1"/><img src="/captcha/1.png"/>"#,
        );
        let err = captcha_host.run(|| RuTracker::search(Query { words: vec!["маяк".into()], ..Query::default() })).unwrap_err();
        assert_eq!(err, Error::login());

        let turnstile_host = Host::new().page(
            "https://rutracker.org/forum/tracker.php",
            r#"<div class="cf-turnstile" data-sitekey="abc"></div>"#,
        );
        let err = turnstile_host.run(|| RuTracker::search(Query { words: vec!["маяк".into()], ..Query::default() })).unwrap_err();
        assert_eq!(err, Error::login());

        let status_403 = Host::new().answer("https://rutracker.org/forum/tracker.php", 403, b"challenge");
        let err = status_403.run(|| RuTracker::search(Query { words: vec!["маяк".into()], ..Query::default() })).unwrap_err();
        assert_eq!(err.code, Some(Code::Login));

        let dl_guest = Host::new().page("https://rutracker.org/forum/dl.php?t=6543210", LOGIN_FORM_HTML.as_bytes().to_vec());
        let err = dl_guest.run(|| RuTracker::resolve(Release { id: Some("6543210".into()), ..Release::default() })).unwrap_err();
        assert_eq!(err.code, Some(Code::Login));

        let dl_403 = Host::new().answer("https://rutracker.org/forum/dl.php?t=6543210", 403, b"cf challenge");
        let err = dl_403.run(|| RuTracker::resolve(Release { id: Some("6543210".into()), ..Release::default() })).unwrap_err();
        assert_eq!(err.code, Some(Code::Login));
    }

    #[test]
    fn latest_paginates_and_empty_search_delegates_to_latest() {
        let host = Host::new().page("https://rutracker.org/forum/tracker.php", SAMPLE_SEARCH_HTML);
        let first = host.run(|| RuTracker::search(Query { words: vec!["!!!".into()], ..Query::default() })).unwrap();
        assert_eq!(first.len(), 2);
        assert_eq!(host.asked()[0].url, "https://rutracker.org/forum/tracker.php");
        let asked = host.asked();
        let form0 = asked[0].form.as_ref().unwrap();
        assert!(form0.contains(&("o".into(), "1".into())));
        assert!(form0.contains(&("nm".into(), String::new())));

        let second = host.run(|| RuTracker::latest(3)).unwrap();
        assert_eq!(second.len(), 2);
        assert_eq!(host.asked()[1].url, "https://rutracker.org/forum/tracker.php?start=100");
    }

    #[test]
    fn search_streams_via_found_and_follows_next_page() {
        let page1_html = format!(
            r#"{SAMPLE_SEARCH_HTML}<div class="pg-jump-menu"><a class="pg" href="tracker.php?search_id=abc&amp;start=50">След.</a></div>"#
        );
        let page2_html = SECOND_SEARCH_HTML;

        let host = Host::new()
            .page("https://rutracker.org/forum/tracker.php", page1_html)
            .page("https://rutracker.org/forum/tracker.php?search_id=abc&start=50", page2_html);
        let items = host.run(|| RuTracker::search(Query { words: vec!["Северный ветер".into()], ..Query::default() })).unwrap();

        assert_eq!(host.asked().len(), 2);
        assert_eq!(host.asked()[1].url, "https://rutracker.org/forum/tracker.php?search_id=abc&start=50");
        assert_eq!(items.len(), 3);

        let shown = host.shown();
        assert_eq!(shown.len(), 2);
        assert_eq!(shown[0].len(), 2);
        assert_eq!(shown[1].len(), 1);
        assert_eq!(shown[1][0].id.as_deref(), Some("999111"));
    }

    #[test]
    fn search_distinguishes_empty_from_broken_layout() {
        let not_found_html = r#"
        <html><body>
          <div id="logged-in-username">anna</div>
          <table id="tor-tbl"><tbody><tr><td class="row1 pad_10 tCenter" colspan="10">Не найдено</td></tr></tbody></table>
        </body></html>
        "#;
        let not_found = Host::new().page("https://rutracker.org/forum/tracker.php", not_found_html);
        let res = not_found.run(|| RuTracker::search(Query { words: vec!["несуществующий".into()], ..Query::default() })).unwrap();
        assert!(res.is_empty());

        let broken_no_table = Host::new().page("https://rutracker.org/forum/tracker.php", SIGNED_IN_INDEX_HTML);
        let err = broken_no_table.run(|| RuTracker::search(Query { words: vec!["маяк".into()], ..Query::default() })).unwrap_err();
        assert_eq!(err.code, None);
        assert!(err.text.contains("#tor-tbl"));

        let broken_rows_html = r#"
        <html><body>
          <div id="logged-in-username">anna</div>
          <table id="tor-tbl"><tbody><tr><td>Неизвестная новая вёрстка</td></tr></tbody></table>
        </body></html>
        "#;
        let broken_rows = Host::new().page("https://rutracker.org/forum/tracker.php", broken_rows_html);
        let err = broken_rows.run(|| RuTracker::search(Query { words: vec!["маяк".into()], ..Query::default() })).unwrap_err();
        assert_eq!(err.code, None);
        assert!(err.text.contains("вёрстка"));
    }

    #[test]
    fn resolve_torrent_and_magnet() {
        let dl_ok = Host::new().page("https://rutracker.org/forum/dl.php?t=6543210", b"d8:announce10:http://tr/e".to_vec());
        let link = dl_ok.run(|| RuTracker::resolve(Release { id: Some("6543210".into()), title: "Film".into(), ..Release::default() })).unwrap();
        assert_eq!(link, Link::Torrent(b"d8:announce10:http://tr/e".to_vec()));

        let magnet_html = r#"
          <div id="logged-in-username">anna</div>
          <a class="magnet-link" href="magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567">Magnet</a>
        "#;
        let magnet_mode = Host::new()
            .page("https://rutracker.org/forum/viewtopic.php?t=6543210", magnet_html)
            .setting("download", "magnet");
        let link = magnet_mode.run(|| RuTracker::resolve(Release { id: Some("6543210".into()), title: "Film".into(), ..Release::default() })).unwrap();
        assert_eq!(link, Link::Magnet("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into()));

        let hash_only_html = r#"<div id="logged-in-username">anna</div><span id="tor-hash">0123456789ABCDEF0123456789ABCDEF01234567</span>"#;
        let dl_fallback = Host::new()
            .page("https://rutracker.org/forum/dl.php?t=6543210", "<div id='logged-in-username'>anna</div>".as_bytes().to_vec())
            .page("https://rutracker.org/forum/viewtopic.php?t=6543210", hash_only_html);
        let link = dl_fallback
            .run(|| RuTracker::resolve(Release { id: Some("6543210".into()), title: "Северный ветер".into(), ..Release::default() }))
            .unwrap();
        assert_eq!(
            link,
            Link::Magnet(
                "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=%D0%A1%D0%B5%D0%B2%D0%B5%D1%80%D0%BD%D1%8B%D0%B9%20%D0%B2%D0%B5%D1%82%D0%B5%D1%80"
                    .into()
            )
        );
    }

    #[test]
    fn inspect_parses_post_body_contents() {
        let topic_html = r#"
        <html><body>
          <div id="logged-in-username">anna</div>
          <div class="post_body">
            <span class="post-b">Год выпуска</span>: 2024<br>
            <span class="post-b">Перевод</span>: Профессиональный (многоголосый закадровый) [HDRezka Studio, Red Head Sound]<br>
            <span class="post-b">Субтитры</span>: Русские (полные, форсированные), английские<br>
            <span class="post-b">Качество</span>: BDRip 1080p<br>
            <span class="post-b">Видео</span>: MPEG-4 AVC, ~11000 Кбит/с, 1920x800<br>
            <span class="post-b">Аудио 1</span>: Русский, AC3, 6 ch, 448 Кбит/с<br>
            <span class="post-b">Аудио 2</span>: Английский, AC3, 6 ch, 448 Кбит/с<br>
          </div>
          <!--/post_body-->
        </body></html>
        "#;

        let host = Host::new().page("https://rutracker.org/forum/viewtopic.php?t=6543210", topic_html);
        let c = host
            .run(|| RuTracker::inspect(Release { id: Some("6543210".into()), title: "North Wind".into(), ..Release::default() }))
            .unwrap();

        assert_eq!(c.height, Some(1080));
        assert_eq!(c.langs, vec!["Русский", "Английский"]);
        assert_eq!(c.studios, vec!["HDRezka Studio", "Red Head Sound"]);
        assert_eq!(c.subs, vec!["Русский", "Английский"]);

        let anime_html = r#"
        <html><body>
          <div id="logged-in-username">anna</div>
          <div class="post_body">
            <span class="post-b">Озвучка</span>: AniLibria / Студийная Банда<br>
            <span class="post-b">Субтитры</span>: отсутствуют<br>
            <span class="post-b">Видео</span>: 1280x720, HEVC<br>
            <span class="post-b">Аудио</span>: Японский (FLAC, 2 ch)<br>
          </div>
        </body></html>
        "#;
        let anime_host = Host::new().page("https://rutracker.org/forum/viewtopic.php?t=777888", anime_html);
        let anime_c = anime_host
            .run(|| RuTracker::inspect(Release { id: Some("777888".into()), ..Release::default() }))
            .unwrap();
        assert_eq!(anime_c.height, Some(720));
        assert_eq!(anime_c.langs, vec!["Японский"]);
        assert_eq!(anime_c.studios, vec!["AniLibria", "Студийная Банда"]);
        assert!(anime_c.subs.is_empty());

        let guest_topic = Host::new().page("https://rutracker.org/forum/viewtopic.php?t=6543210", LOGIN_FORM_HTML);
        let err = guest_topic
            .run(|| RuTracker::inspect(Release { id: Some("6543210".into()), ..Release::default() }))
            .unwrap_err();
        assert_eq!(err, Error::login());
    }

    #[test]
    fn wire_roundtrip() {
        let (about, _) = wire::reply(&glue::describe::<RuTracker>()).unwrap();
        assert_eq!(about["key"], "rutracker");
        assert_eq!(about["version"], "2.1.0");
        assert!(about["signIn"]["ways"].as_array().unwrap().len() == 2);

        let guest = Host::new().page("https://rutracker.org/forum/index.php", LOGIN_FORM_HTML);
        let check_raw = guest.run(|| glue::call::<RuTracker>(&wire::pack(&Call::CheckSettings, &[])));
        let check_err = wire::reply(&check_raw).unwrap_err();
        assert_eq!(check_err, Error::login());

        let ok_host = Host::new()
            .page("https://rutracker.org/forum/tracker.php", SAMPLE_SEARCH_HTML)
            .page(
                "https://rutracker.org/forum/viewtopic.php?t=6543210",
                r#"<div id="logged-in-username">anna</div><div class="post_body">Качество: 1080p<br>Перевод: LostFilm</div>"#,
            );
        let raw = ok_host.run(|| glue::call::<RuTracker>(&wire::pack(&Call::Search(Query { words: vec!["ветер".into()], ..Query::default() }), &[])));
        let (found, _) = wire::reply(&raw).unwrap();
        assert_eq!(found.as_array().unwrap().len(), 2);

        let inspect_call = Call::Inspect(Release { id: Some("6543210".into()), title: "Северный ветер".into(), ..Release::default() });
        let inspect_raw = ok_host.run(|| glue::call::<RuTracker>(&wire::pack(&inspect_call, &[])));
        let (contents, _) = wire::reply(&inspect_raw).unwrap();
        assert_eq!(contents["height"], 1080);
        assert_eq!(contents["studios"], json!(["LostFilm"]));
    }
}
