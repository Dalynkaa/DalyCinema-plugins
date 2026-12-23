//! Полка на главной: открытые фильмы студии Blender.
use dalycinema_plugin::*;

/// Номера TMDB: Spring, Cosmos Laundromat, Tears of Steel, Sintel, Big Buck Bunny, Elephants Dream.
const FILMS: [i64; 6] = [593048, 358332, 133701, 45745, 10378, 9761];

struct Blender;
impl Plugin for Blender {
    fn about() -> About {
        About::new("blender-films", "Открытые фильмы Blender", env!("CARGO_PKG_VERSION"))
            .description("Полка с мультфильмами, которые студия Blender выпустила под свободной лицензией")
            .author("DalyCinema")
            .homepage("https://studio.blender.org/films/")
            .icon(include_bytes!("icon.svg"))
            .categories(&["Полки"])
            .provides(&[Can::Shelves])
            .setting(Setting::text("title", "Название полки").default("Открытые фильмы Blender"))
    }

    fn shelves() -> Result<Vec<Shelf>> {
        let title = setting("title")?.unwrap_or_default();
        Ok(vec![Shelf { key: "films".into(), title, items: FILMS.map(ShelfItem::movie).into() }])
    }
}
export_plugin!(Blender);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shelf() {
        let shelves = testing::Host::new().setting("title", "Blender").run(Blender::shelves).unwrap();
        assert_eq!((shelves[0].title.as_str(), shelves[0].items.len()), ("Blender", FILMS.len()));
    }
}
