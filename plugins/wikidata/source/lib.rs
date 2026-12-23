//! Поставщик описаний: Викиданные, а рассказ о фильме — из Википедии. Ключа не нужно.
//!
//! Номера в чужих базах у Викиданных есть почти у каждого фильма, поэтому тайтл узнаётся точно, а не по похожему названию.
use std::{collections::BTreeMap, time::Duration};

use dalycinema_plugin::*;

const API: &str = "https://www.wikidata.org/w/api.php";
const DAY: Duration = Duration::from_secs(24 * 3600);
/// Фильмы и сериалы вместе с мультфильмами, аниме и телефильмами: подвидов поиск сам не раскрывает
const MOVIES: &str = "P31=Q11424|P31=Q506240|P31=Q202866|P31=Q29168811|P31=Q20650540|P31=Q24862|P31=Q24869|P31=Q93204";
const SERIES: &str = "P31=Q5398426|P31=Q1259759|P31=Q581714|P31=Q63952888|P31=Q526877|P31=Q117467246|P31=Q113687694";
/// Главных ролей хватает и для страницы, и для поиска
const CAST: usize = 20;

struct Wikidata;
impl Plugin for Wikidata {
    fn about() -> About {
        About::new("wikidata", "Викиданные", env!("CARGO_PKG_VERSION"))
            .description("Названия, даты, люди и страны из Викиданных, рассказ — из Википедии. Без ключа")
            .author("DalyCinema")
            .icon(include_bytes!("icon.svg"))
            .homepage("https://www.wikidata.org")
            .categories(&["Информация"])
            .provides(&[Can::Metadata])
            .hosts(&["www.wikidata.org", "*.wikipedia.org", "commons.wikimedia.org", "upload.wikimedia.org"])
            .link("https://www.wikidata.org/wiki/{id}")
            .license("Викиданные — CC0. Рассказы из Википедии — CC BY-SA 4.0, картинки — на условиях, указанных на Викискладе")
            .setting(Setting::switch("wikipedia", "Рассказы из Википедии").default(true))
    }

    fn find(q: MetaQuery) -> Result<Vec<MetaHit>> {
        let movie = q.kind == "movie";
        // Сериал в TMDB и фильм с тем же номером — разные вещи
        let numbers = [(if movie { "P4947" } else { "P4983" }, "tmdb"), ("P345", "imdb"), ("P8729", "anilist"), ("P8600", "tvmaze")];
        for (property, base) in numbers {
            let Some(id) = q.ids.get(base).filter(|id| id.chars().all(|c| c.is_ascii_alphanumeric())) else { continue };
            let found = search(&format!("haswbstatement:{property}={id}"))?;
            if !found.is_empty() {
                return hits(&found, &q.lang, movie);
            }
        }
        let title: String = q.title.replace(|c: char| !c.is_alphanumeric(), " ");
        if title.trim().is_empty() {
            return Ok(vec![]);
        }
        hits(&search(&format!("{} haswbstatement:{}", title.trim(), if movie { MOVIES } else { SERIES }))?, &q.lang, movie)
    }

    fn details(id: String, lang: String) -> Result<Meta> {
        let lang = short(&lang);
        let all = entities(std::slice::from_ref(&id), "labels|aliases|claims|sitelinks", &lang)?;
        let e = all.get(&id).or_fail("в Викиданных такого больше нет")?;
        let one = |p: &str| items(e, p).into_iter().next();
        let cast: Vec<(String, Option<String>)> = claims(e, "P161").filter_map(|c| Some((item(c)?, role(c)))).take(CAST).collect();
        let jobs = [("P57", "director"), ("P58", "writer"), ("P86", "composer"), ("P170", "creator"), ("P162", "producer")];
        let crew: Vec<(String, &str)> =
            jobs.iter().flat_map(|(p, job)| items(e, p).into_iter().take(5).map(move |id| (id, *job))).collect();

        // Имена, коды стран и языков лежат у других записей: их спрашиваем одним разом
        let (genres, studios, countries) = (items(e, "P136"), items(e, "P272"), items(e, "P495"));
        let (language, series) = (one("P364"), one("P179"));
        let mut names: Vec<String> = cast.iter().map(|c| c.0.clone()).chain(crew.iter().map(|c| c.0.clone())).collect();
        names.extend(cast.iter().filter_map(|c| c.1.clone()).filter(|r| is_id(r)));
        names.extend(genres.iter().chain(&studios).chain(&countries).chain(&language).chain(&series).cloned());
        names.sort();
        names.dedup();
        let known = entities(&names, "labels|claims", &lang)?;
        let named = |id: &String| known.get(id).and_then(|x| label(x, &lang));
        let person = |id: &String, job: &str, role: Option<String>| {
            let name = named(id)?;
            Some(MetaPerson { id: id.clone(), name, job: job.into(), role, photo: known.get(id).and_then(|x| picture(x, "P18", 400)) })
        };
        let role = |r: &Option<String>| r.as_ref().and_then(|r| if is_id(r) { named(r) } else { Some(r.clone()) });
        let people =
            cast.iter().filter_map(|(id, r)| person(id, "actor", role(r))).chain(crew.iter().filter_map(|(id, job)| person(id, job, None)));

        let released = dates(e, "P577").into_iter().chain(dates(e, "P580")).min();
        let ended = dates(e, "P582").into_iter().max();
        let native = claims(e, "P1476").find_map(|c| value(c)["text"].as_str().map(str::to_string));
        Ok(Meta {
            title: label(e, &lang),
            original_title: native.or_else(|| label(e, "en")),
            aliases: aliases(e, &lang),
            overview: if setting("wikipedia")?.unwrap_or(true) { story(e, &lang) } else { None },
            year: released.as_ref().and_then(|d| d.get(..4)?.parse().ok()),
            end_year: ended.as_ref().and_then(|d| d.get(..4)?.parse().ok()),
            release_date: released.filter(|d| d.len() == 10),
            runtime_min: claims(e, "P2047").find_map(minutes),
            original_lang: language.and_then(|l| text(known.get(&l)?, "P218")),
            genres: genres.iter().filter_map(named).map(|g| genre(&g)).collect(),
            studios: studios.iter().filter_map(named).collect(),
            countries: countries.iter().filter_map(|c| text(known.get(c)?, "P297")).collect(),
            people: people.collect(),
            franchise: series.and_then(|s| Some(Franchise { name: named(&s)?, id: s })),
            poster: picture(e, "P3383", 1000),
            logo: picture(e, "P154", 800),
            ids: ids(e),
            ..Meta::default()
        })
    }

    fn ratings(known: Ids) -> Result<Vec<Rating>> {
        // Без номера записи пришлось бы искать, а этим занят `find`
        let Some(id) = known.get("wikidata") else { return Ok(vec![]) };
        let all = entities(std::slice::from_ref(id), "labels|aliases|claims|sitelinks", "ru")?;
        let Some(e) = all.get(id) else { return Ok(vec![]) };
        // Оценка без сайта, который её поставил, ни о чём не говорит
        let sites =
            [("Q105584", "rotten-tomatoes", "Rotten Tomatoes"), ("Q150248", "metacritic", "Metacritic"), ("Q37312", "imdb", "IMDb")];
        let one = |c: &Value| {
            let by = qualifier(c, "P447").and_then(|v| v["id"].as_str().map(str::to_string))?;
            let (_, source, name) = sites.iter().find(|s| s.0 == by)?;
            let (value, max) = share(value(c).as_str()?)?;
            Some(Rating { source: (*source).into(), name: (*name).into(), value, max, ..Rating::default() })
        };
        Ok(claims(e, "P444").filter_map(one).collect())
    }

    fn person(id: String, lang: String) -> Result<PersonMeta> {
        let lang = short(&lang);
        let all = entities(std::slice::from_ref(&id), "labels|descriptions|claims|sitelinks", &lang)?;
        let e = all.get(&id).or_fail("в Викиданных такого человека нет")?;
        let day = |p: &str| dates(e, p).into_iter().next();
        let bio = if setting("wikipedia")?.unwrap_or(true) { story(e, &lang) } else { None };
        Ok(PersonMeta {
            name: label(e, &lang).unwrap_or_default(),
            bio: bio.or_else(|| e["descriptions"][&lang]["value"].as_str().map(str::to_string)),
            photo: picture(e, "P18", 600),
            born: day("P569"),
            died: day("P570"),
            ids: BTreeMap::from([("wikidata".into(), id)]),
        })
    }
}
export_plugin!(Wikidata);

fn short(lang: &str) -> String {
    lang.split('-').next().filter(|l| !l.is_empty()).unwrap_or("ru").to_lowercase()
}
fn is_id(s: &str) -> bool {
    s.strip_prefix('Q').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn search(what: &str) -> Result<Vec<String>> {
    let found =
        fetch(API).query("action", "query").query("list", "search").query("srsearch", what).query("srlimit", 10).query("format", "json");
    let found: Value = found.cache(DAY).json()?;
    let rows = found["query"]["search"].as_array().or_fail("Викиданные ответили без списка")?;
    Ok(rows.iter().filter_map(|r| r["title"].as_str()).filter(|t| is_id(t)).map(str::to_string).collect())
}
/// Записи по номерам: за раз их отдают не больше полусотни.
fn entities(ids: &[String], props: &str, lang: &str) -> Result<BTreeMap<String, Value>> {
    let ids: Vec<&String> = ids.iter().filter(|i| is_id(i)).collect();
    let ask = |part: &[&String]| {
        let list = part.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("|");
        let get = fetch(API).query("action", "wbgetentities").query("ids", list).query("props", props).query("format", "json");
        // `mul` — подпись, одинаковая на всех языках
        get.query("languages", format!("{lang}|en|mul")).cache(DAY)
    };
    let mut out = BTreeMap::new();
    for answer in fetch_all(ids.chunks(50).map(ask).collect())? {
        let all: Value = answer?.ok()?.json()?;
        let all = all["entities"].as_object().or_fail("Викиданные ответили без записей")?;
        out.extend(all.iter().filter(|(_, e)| e["missing"].is_null()).map(|(k, v)| (k.clone(), v.clone())));
    }
    Ok(out)
}

fn hits(found: &[String], lang: &str, movie: bool) -> Result<Vec<MetaHit>> {
    let lang = short(lang);
    let all = entities(found, "labels|claims", &lang)?;
    let hit = |id: &String| {
        let e = all.get(id)?;
        let released = dates(e, "P577").into_iter().chain(dates(e, "P580")).min();
        Some(MetaHit {
            id: id.clone(),
            kind: if movie { "movie" } else { "series" }.into(),
            title: label(e, &lang)?,
            original_title: claims(e, "P1476").find_map(|c| value(c)["text"].as_str().map(str::to_string)).or_else(|| label(e, "en")),
            year: released.and_then(|d| d.get(..4)?.parse().ok()),
            poster: picture(e, "P3383", 500),
            ids: ids(e),
            ..MetaHit::default()
        })
    };
    Ok(found.iter().filter_map(hit).collect())
}

// ─── Устройство записи ───

/// Утверждения о свойстве, кроме отменённых: предпочтённые впереди.
fn claims<'a>(e: &'a Value, property: &str) -> impl Iterator<Item = &'a Value> {
    let mut all: Vec<&Value> = e["claims"][property].as_array().into_iter().flatten().filter(|c| c["rank"] != "deprecated").collect();
    all.sort_by_key(|c| c["rank"] != "preferred");
    all.into_iter()
}
fn value(claim: &Value) -> &Value {
    &claim["mainsnak"]["datavalue"]["value"]
}
fn qualifier<'a>(claim: &'a Value, property: &str) -> Option<&'a Value> {
    claim["qualifiers"][property].as_array()?.first().map(|q| &q["datavalue"]["value"])
}
fn item(claim: &Value) -> Option<String> {
    value(claim)["id"].as_str().map(str::to_string)
}
fn items(e: &Value, property: &str) -> Vec<String> {
    claims(e, property).filter_map(item).collect()
}
fn text(e: &Value, property: &str) -> Option<String> {
    claims(e, property).find_map(|c| value(c).as_str().map(str::to_string))
}
fn label(e: &Value, lang: &str) -> Option<String> {
    [lang, "mul", "en"].iter().find_map(|l| e["labels"][l]["value"].as_str()).map(str::to_string)
}
fn aliases(e: &Value, lang: &str) -> Vec<String> {
    let own = [lang, "en"].into_iter().flat_map(|l| e["aliases"][l].as_array().into_iter().flatten()).filter_map(|a| a["value"].as_str());
    own.chain(e["labels"]["en"]["value"].as_str()).map(str::to_string).take(20).collect()
}
/// «2024-05-17», «2024-05» или «2024» — смотря что известно.
fn dates(e: &Value, property: &str) -> Vec<String> {
    let one = |c: &Value| {
        let (time, precision) = (value(c)["time"].as_str()?.strip_prefix('+')?, value(c)["precision"].as_i64()?);
        let len = match precision {
            11.. => 10,
            10 => 7,
            9 => 4,
            _ => return None,
        };
        time.get(..len).map(str::to_string)
    };
    claims(e, property).filter_map(one).collect()
}
/// Длительность измерена в минутах, а изредка в секундах и часах.
fn minutes(claim: &Value) -> Option<i32> {
    let amount: f64 = value(claim)["amount"].as_str()?.trim_start_matches('+').parse().ok()?;
    let part = match value(claim)["unit"].as_str()?.rsplit('/').next()? {
        "Q7727" => 1.0,
        "Q11574" => 1.0 / 60.0,
        "Q25235" => 60.0,
        _ => return None,
    };
    Some((amount * part).round() as i32).filter(|m| *m > 0)
}
/// Персонаж: ссылкой на запись или словами.
fn role(claim: &Value) -> Option<String> {
    let id = qualifier(claim, "P453").and_then(|v| v["id"].as_str());
    id.or_else(|| qualifier(claim, "P4633")?.as_str()).map(str::to_string)
}
/// «8.1/10», «94%» → сколько из скольких.
fn share(s: &str) -> Option<(f32, f32)> {
    let s = s.trim().replace(',', ".");
    match s.strip_suffix('%') {
        Some(n) => Some((n.trim().parse().ok()?, 100.0)),
        None => s.split_once('/').and_then(|(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?))),
    }
}
/// «научно-фантастический фильм» → «научно-фантастический», «фильм-драма» → «драма».
fn genre(name: &str) -> String {
    let short = name.strip_prefix("фильм-").or(name.strip_suffix(" фильм")).or(name.strip_suffix(" film")).unwrap_or(name);
    short.trim().to_string()
}
fn picture(e: &Value, property: &str, width: u32) -> Option<String> {
    let file = text(e, property)?.replace(' ', "_");
    Some(format!("https://commons.wikimedia.org/wiki/Special:FilePath/{}?width={width}", encode(&file)))
}
fn ids(e: &Value) -> Ids {
    let all = [("P4947", "tmdb"), ("P4983", "tmdb"), ("P345", "imdb"), ("P8729", "anilist"), ("P8600", "tvmaze")];
    all.iter().filter_map(|(p, base)| Some((base.to_string(), text(e, p)?))).collect()
}

/// Начало статьи на нужном языке. Нет её — рассказа не будет: остальное и так известно.
fn story(e: &Value, lang: &str) -> Option<String> {
    let article = e["sitelinks"][format!("{lang}wiki")]["title"].as_str()?;
    let page = format!("https://{lang}.wikipedia.org/api/rest_v1/page/summary/{}", encode(&article.replace(' ', "_")));
    let found: Value = match fetch(page).cache(DAY).json() {
        Ok(v) => v,
        Err(e) => {
            log(Level::Warn, format_args!("Википедия: {e}"));
            return None;
        }
    };
    let text = found["extract"].as_str().map(str::trim).filter(|t| !t.is_empty())?;
    Some(format!("{text}\n\nВикипедия, CC BY-SA 4.0"))
}

#[cfg(test)]
mod tests {
    use dalycinema_plugin::testing::Host;

    use super::*;

    fn claim(value: Value) -> Value {
        json!({"rank": "normal", "mainsnak": {"datavalue": {"value": value}}})
    }

    #[test]
    fn describes_a_film() {
        let beacon = json!({
            "labels": {"ru": {"value": "Маяк на краю"}, "en": {"value": "The Edge Beacon"}},
            "aliases": {"ru": [{"value": "Маяк"}]},
            "sitelinks": {"ruwiki": {"title": "Маяк на краю"}},
            "claims": {
                "P577": [claim(json!({"time": "+2024-09-01T00:00:00Z", "precision": 11})), claim(json!({"time": "+2024-05-17T00:00:00Z", "precision": 11})),
                    {"rank": "deprecated", "mainsnak": {"datavalue": {"value": {"time": "+1999-01-01T00:00:00Z", "precision": 11}}}}],
                "P2047": [claim(json!({"amount": "+101", "unit": "http://www.wikidata.org/entity/Q7727"}))],
                "P4947": [claim(json!("900001"))], "P345": [claim(json!("tt9000001"))],
                "P136": [claim(json!({"id": "Q3"}))], "P495": [claim(json!({"id": "Q4"}))], "P57": [claim(json!({"id": "Q5"}))],
                "P161": [{"rank": "normal", "mainsnak": {"datavalue": {"value": {"id": "Q6"}}}, "qualifiers": {"P4633": [{"datavalue": {"value": "Смотритель"}}]}}],
                "P3383": [claim(json!("Beacon poster.jpg"))],
                "P444": [{"rank": "normal", "mainsnak": {"datavalue": {"value": "94%"}}, "qualifiers": {"P447": [{"datavalue": {"value": {"id": "Q105584"}}}]}},
                    claim(json!("7/10"))]
            }
        });
        // Сервер-заглушка отвечает по адресу без запроса, поэтому в одном ответе — все записи
        let all = json!({"query": {"search": [{"title": "Q1"}, {"title": "Property:P1"}]}, "entities": {
            "Q1": beacon, "Q2": {"missing": ""},
            "Q3": {"labels": {"ru": {"value": "фильм-драма"}}}, "Q4": {"labels": {"ru": {"value": "Ория"}}, "claims": {"P297": [claim(json!("OR"))]}},
            "Q5": {"labels": {"ru": {"value": "Анна Демо"}}}, "Q6": {"labels": {"en": {"value": "Bo Demo"}}, "claims": {"P18": [claim(json!("Bo.jpg"))]}}}});
        let host = Host::new().page(API, all.to_string()).page(
            "https://ru.wikipedia.org/api/rest_v1/page/summary/%D0%9C%D0%B0%D1%8F%D0%BA_%D0%BD%D0%B0_%D0%BA%D1%80%D0%B0%D1%8E",
            r#"{"extract": "Смотритель гасит свет."}"#,
        );
        let q = MetaQuery {
            kind: "movie".into(),
            title: "Маяк".into(),
            ids: Ids::from([("tmdb".into(), "900001".into())]),
            lang: "ru".into(),
            ..MetaQuery::default()
        };
        let found = host.run(|| Wikidata::find(q)).unwrap();
        assert_eq!((found[0].title.as_str(), found[0].year, found[0].ids["imdb"].as_str()), ("Маяк на краю", Some(2024), "tt9000001"));
        assert!(host.asked()[0].url.contains(&encode("haswbstatement:P4947=900001")));

        let m = host.run(|| Wikidata::details("Q1".into(), "ru-RU".into())).unwrap();
        assert_eq!(
            (m.release_date.as_deref(), m.runtime_min, m.original_title.as_deref()),
            (Some("2024-05-17"), Some(101), Some("The Edge Beacon"))
        );
        assert_eq!((m.genres, m.countries), (vec!["драма".to_string()], vec!["OR".to_string()]));
        assert_eq!(m.overview.as_deref(), Some("Смотритель гасит свет.\n\nВикипедия, CC BY-SA 4.0"));
        let people: Vec<_> = m.people.iter().map(|p| (p.name.as_str(), p.job.as_str(), p.role.as_deref())).collect();
        assert_eq!(people, [("Bo Demo", "actor", Some("Смотритель")), ("Анна Демо", "director", None)]);
        assert_eq!(m.poster.as_deref(), Some("https://commons.wikimedia.org/wiki/Special:FilePath/Beacon_poster.jpg?width=1000"));
        assert!(host.run(|| Wikidata::details("Q2".into(), "ru".into())).is_err());

        let scores = host.run(|| Wikidata::ratings(Ids::from([("wikidata".into(), "Q1".into())]))).unwrap();
        assert_eq!(scores.iter().map(|r| (r.source.as_str(), r.value, r.max)).collect::<Vec<_>>(), [("rotten-tomatoes", 94.0, 100.0)]);
    }

    #[test]
    fn small_things() {
        assert_eq!((share("8.1/10"), share("94 %"), share("хорошо")), (Some((8.1, 10.0)), Some((94.0, 100.0)), None));
        assert_eq!((genre("научно-фантастический фильм"), genre("драма")), ("научно-фантастический".into(), "драма".into()));
        assert!(is_id("Q42") && !is_id("P31") && !is_id("Q") && !is_id("Q1|Q2"));
    }
}
