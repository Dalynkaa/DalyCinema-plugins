//! Приёмник событий: шлёт новости сервера на телефон через ntfy.sh.
use dalycinema_plugin::*;

struct Ntfy;
impl Plugin for Ntfy {
    fn about() -> About {
        About::new("ntfy", "ntfy", env!("CARGO_PKG_VERSION"))
            .description("Новые серии, заявки и неполадки — уведомлением на телефон")
            .author("DalyCinema")
            .homepage("https://ntfy.sh")
            .icon(include_bytes!("icon.svg"))
            .categories(&["Уведомления"])
            .provides(&[Can::Events])
            .hosts(&["ntfy.sh"])
            // Тема у ntfy.sh — сразу и адрес, и пароль: кто её знает, тот читает
            .setting(Setting::secret("topic", "Тема").note("Длинное случайное имя: по нему сообщения может прочесть любой").required())
            .setting(Setting::switch("problems", "Только неполадки").default(false))
    }

    fn event(e: Event) -> Result<()> {
        if setting("problems")?.unwrap_or(false) && !["problem", "test"].contains(&e.kind.as_str()) {
            return Ok(());
        }
        let topic: String = setting("topic")?.or_fail("не задана тема")?;
        let priority = if e.kind == "problem" { 4 } else { 3 };
        let message = json!({"topic": topic, "title": e.title, "message": e.text, "click": e.url, "priority": priority});
        post("https://ntfy.sh/").send_json(&message).send()?.ok()?;
        log(Level::Info, format_args!("отправлено: {}", e.title));
        Ok(())
    }
}
export_plugin!(Ntfy);

#[cfg(test)]
mod tests {
    use dalycinema_plugin::testing::Host;

    use super::*;

    #[test]
    fn sends_what_was_asked() {
        let host = Host::new().page("https://ntfy.sh/", "{}").setting("topic", "demo-1f8a").setting("problems", true);
        let event =
            |kind: &str| Event { kind: kind.into(), title: "Маяк".into(), text: "Новая серия".into(), ..Event::default() };
        host.run(|| Ntfy::event(event("episode"))).unwrap();
        assert!(host.asked().is_empty());
        host.run(|| Ntfy::event(event("problem"))).unwrap();
        let sent: Value = serde_json::from_slice(&host.asked()[0].body).unwrap();
        assert_eq!((&sent["topic"], &sent["title"], &sent["priority"]), (&json!("demo-1f8a"), &json!("Маяк"), &json!(4)));
        assert!(Host::new().run(|| Ntfy::event(event("test"))).is_err());
    }
}
