//! Фильмы, перешедшие в общественное достояние, из Internet Archive: и раздачи, и их описания.
use std::time::Duration;

use dalycinema_plugin::*;

struct Archive;
impl Plugin for Archive {
    fn about() -> About {
        About::new("internet-archive", "Internet Archive", "1.1.0")
            .description("Старое кино, которое стало общественным достоянием: раздачи, описания и обложки")
            .icon(include_bytes!("icon.svg"))
            .categories(&["Раздачи", "Информация"])
            .link("https://archive.org/details/{id}")
            .license("Описания и обложки — от тех, кто выложил фильм; условия указаны на его странице в архиве")
            .changelog("**1.1.0** — описания и обложки фильмов архива.")
            .author("DalyCinema")
            .homepage("https://archive.org/details/feature_films")
            .provides(&[Can::Indexer, Can::Metadata])
            // Файлы лежат на серверах вида ia800300.us.archive.org
            .hosts(&["archive.org", "*.archive.org"])
            .setting(Setting::text("collection", "Коллекция").note("Имя из адреса archive.org/details/…").default("feature_films"))
    }

    fn search(q: Query) -> Result<Vec<Release>> {
        let names: Vec<String> = q.words.iter().map(|w| plain(w)).filter(|w| !w.is_empty()).map(|w| format!("({w})")).collect();
        if names.is_empty() { Self::latest(1) } else { find(&format!(" AND title:({})", names.join(" OR ")), "downloads desc", 1) }
    }

    fn latest(page: u32) -> Result<Vec<Release>> {
        find("", "publicdate desc", page)
    }

    fn find(q: MetaQuery) -> Result<Vec<MetaHit>> {
        let title = plain(&q.title);
        if q.kind != "movie" || title.is_empty() {
            return Ok(vec![]);
        }
        let found = ask(&format!(" AND title:({title})"), "downloads desc", 1)?;
        Ok(found.iter().filter_map(card).collect())
    }

    fn details(id: String, _lang: String) -> Result<Meta> {
        let found: Value = fetch(format!("https://archive.org/metadata/{}", encode(&id))).cache(DAY).json()?;
        let about = &found["metadata"];
        let title = one(&about["title"]).or_fail("в архиве такого больше нет")?;
        let released = one(&about["date"]).filter(|d| d.len() == 10);
        let director =
            one(&about["director"]).map(|name| MetaPerson { id: name.clone(), name, job: "director".into(), ..MetaPerson::default() });
        Ok(Meta {
            title: Some(title),
            overview: one(&about["description"]).map(|d| words(&d)).filter(|d| !d.is_empty()),
            year: year(&about["year"]).or_else(|| released.as_ref()?.get(..4)?.parse().ok()),
            release_date: released,
            runtime_min: one(&about["runtime"]).and_then(|r| minutes(&r)),
            people: director.into_iter().collect(),
            poster: Some(cover(&id)),
            ..Meta::default()
        })
    }
}
export_plugin!(Archive);

/// Знаки в названии поиск архива принял бы за свой язык запросов.
fn plain(words: &str) -> String {
    let words = words.replace(|c: char| !c.is_alphanumeric(), " ");
    words.split_whitespace().filter(|w| !["AND", "OR", "NOT"].contains(w)).collect::<Vec<_>>().join(" ")
}

const DAY: Duration = Duration::from_secs(24 * 3600);

fn find(cond: &str, sort: &str, page: u32) -> Result<Vec<Release>> {
    Ok(ask(cond, sort, page)?.iter().filter_map(release).collect())
}
fn ask(cond: &str, sort: &str, page: u32) -> Result<Vec<Value>> {
    let collection: String = setting("collection")?.unwrap_or_default();
    let collection: String = collection.chars().filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).collect();
    let found: Value = fetch("https://archive.org/advancedsearch.php")
        .query("q", format!("mediatype:movies AND collection:{collection} AND format:\"Archive BitTorrent\"{cond}"))
        .query("fl", "identifier,title,year,item_size,publicdate")
        .query("sort", sort)
        .query("rows", 50)
        .query("page", page)
        .query("output", "json")
        .json()?;
    Ok(found["response"]["docs"].as_array().or_fail("архив ответил без списка")?.clone())
}

fn release(row: &Value) -> Option<Release> {
    let (id, title) = (row["identifier"].as_str()?, row["title"].as_str()?);
    let year = year(&row["year"]).map(|y| y.to_string()).filter(|y| !title.contains(y));
    Some(Release {
        title: year.map_or(title.into(), |y| format!("{title} ({y})")),
        link: Some(format!("https://archive.org/download/{id}/{id}_archive.torrent")),
        size_bytes: row["item_size"].as_i64().unwrap_or(0),
        published: row["publicdate"].as_str().map(Into::into),
        ..Release::default()
    })
}

fn card(row: &Value) -> Option<MetaHit> {
    let (id, title) = (row["identifier"].as_str()?, row["title"].as_str()?);
    // Год часто стоит прямо в названии: «The Beacon (1931)»
    let named = title.strip_suffix(')').and_then(|t| t.rsplit_once(" (")).and_then(|(t, y)| Some((t, y.parse().ok()?)));
    Some(MetaHit {
        id: id.into(),
        kind: "movie".into(),
        title: named.map_or(title, |n| n.0).into(),
        year: year(&row["year"]).or(named.map(|n| n.1)),
        poster: Some(cover(id)),
        ..MetaHit::default()
    })
}
fn cover(id: &str) -> String {
    format!("https://archive.org/services/img/{}", encode(id))
}
/// Поле бывает строкой, числом и списком.
fn one(v: &Value) -> Option<String> {
    match v {
        Value::Array(l) => one(l.first()?),
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
fn year(v: &Value) -> Option<i32> {
    one(v)?.parse().ok().filter(|y| (1870..2200).contains(y))
}
/// «1:12:30», «72:30», «72 min».
fn minutes(s: &str) -> Option<i32> {
    let part = |s: &str| s.trim().parse::<i32>().ok();
    let found = match s.split(':').collect::<Vec<_>>()[..] {
        [h, m, _] => part(h)? * 60 + part(m)?,
        [m, _] => part(m)?,
        _ => part(s.split_whitespace().next()?)?,
    };
    Some(found).filter(|m| (1..=1000).contains(m))
}
/// Рассказ в архиве — кусок страницы: остаются одни слова.
fn words(html: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in html.replace("<br", "\n<br").replace("</p>", "\n</p>").chars() {
        match c {
            '<' => inside = true,
            '>' if inside => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n").chars().take(4000).collect()
}

#[cfg(test)]
mod tests {
    use dalycinema_plugin::testing::Host;

    use super::*;

    #[test]
    fn finds_films() {
        let answer = r#"{"response": {"docs": [
            {"identifier": "beacon_1931", "title": "The Beacon", "year": 1931, "item_size": 734003200, "publicdate": "2010-05-01T00:00:00Z"},
            {"identifier": "harbour", "title": "Harbour 1927", "year": "1927"}, {"identifier": "undated", "title": "Undated", "year": null}, {"identifier": "nameless"}]}}"#;
        let host = Host::new().page("https://archive.org/advancedsearch.php", answer).setting("collection", "feature_films");
        let query = Query { words: vec!["The Beacon: (1931)".into(), "Маяк".into()], ..Query::default() };
        let found = host.run(|| Archive::search(query)).unwrap();
        assert_eq!(found.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["The Beacon (1931)", "Harbour 1927", "Undated"]);
        assert_eq!(found[0].link.as_deref(), Some("https://archive.org/download/beacon_1931/beacon_1931_archive.torrent"));
        assert_eq!(found[0].size_bytes, 700 << 20);
        let url = &host.asked()[0].url;
        assert!(url.contains(&encode("title:((The Beacon 1931) OR (Маяк))")) && url.contains("feature_films"), "{url}");
    }

    #[test]
    fn describes_films() {
        let list = r#"{"response": {"docs": [{"identifier": "beacon_1931", "title": "The Beacon", "year": "1931"}]}}"#;
        let about = r#"{"metadata": {"title": "The Beacon", "description": ["<p>A keeper &amp; <b>his</b> light.</p>Restored."], "date": "1931-04-02",
            "runtime": "1:12:30", "director": "Ann Demo"}}"#;
        let host = Host::new()
            .page("https://archive.org/advancedsearch.php", list)
            .page("https://archive.org/metadata/beacon_1931", about)
            .setting("collection", "feature_films");
        let q = MetaQuery { kind: "movie".into(), title: "The Beacon".into(), ..MetaQuery::default() };
        let found = host.run(|| <Archive as Plugin>::find(q)).unwrap();
        assert_eq!((found[0].id.as_str(), found[0].year), ("beacon_1931", Some(1931)));
        let m = host.run(|| Archive::details("beacon_1931".into(), "ru".into())).unwrap();
        assert_eq!(m.overview.as_deref(), Some("A keeper & his light.\nRestored."));
        assert_eq!((m.year, m.runtime_min, m.people[0].name.as_str()), (Some(1931), Some(72), "Ann Demo"));
        assert_eq!(m.poster.as_deref(), Some("https://archive.org/services/img/beacon_1931"));
        let series = MetaQuery { kind: "series".into(), title: "The Beacon".into(), ..MetaQuery::default() };
        assert!(host.run(|| <Archive as Plugin>::find(series)).unwrap().is_empty());
    }
}
