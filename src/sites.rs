const KNOWN: [(&str, &str); 29] = [
    ("open.spotify.com", "Spotify"),
    ("spotify.com", "Spotify"),
    ("music.youtube.com", "YouTube Music"),
    ("youtube.com", "YouTube"),
    ("youtube-nocookie.com", "YouTube"),
    ("youtu.be", "YouTube"),
    ("soundcloud.com", "SoundCloud"),
    ("music.apple.com", "Apple Music"),
    ("podcasts.apple.com", "Apple Podcasts"),
    ("tv.apple.com", "Apple TV"),
    ("music.amazon.com", "Amazon Music"),
    ("tidal.com", "TIDAL"),
    ("deezer.com", "Deezer"),
    ("bandcamp.com", "Bandcamp"),
    ("joox.com", "JOOX"),
    ("netflix.com", "Netflix"),
    ("primevideo.com", "Prime Video"),
    ("disneyplus.com", "Disney+"),
    ("hotstar.com", "Hotstar"),
    ("vidio.com", "Vidio"),
    ("twitch.tv", "Twitch"),
    ("vimeo.com", "Vimeo"),
    ("bilibili.com", "Bilibili"),
    ("bilibili.tv", "Bilibili"),
    ("tiktok.com", "TikTok"),
    ("instagram.com", "Instagram"),
    ("facebook.com", "Facebook"),
    ("x.com", "X"),
    ("discord.com", "Discord"),
];
const BROWSERS: [&str; 9] = [
    "firefox",
    "chromium",
    "chrome",
    "google-chrome",
    "brave",
    "vivaldi",
    "opera",
    "edge",
    "microsoft-edge",
];

fn host(address: &str) -> Option<String> {
    let rest = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"))?;
    let place = rest.split(['/', '?', '#']).next()?;
    let place = place.rsplit('@').next()?;
    let place = place.split(':').next()?.trim_end_matches('.');
    let simple = |letter: char| letter.is_alphanumeric() || matches!(letter, '.' | '-');
    let sound = !place.is_empty() && place.chars().all(simple);
    sound.then(|| place.to_lowercase())
}

pub fn is_browser(player: &str) -> bool {
    BROWSERS.contains(&player.to_lowercase().as_str())
}

pub fn name(address: &str, browser: bool) -> Option<String> {
    let host = host(address)?;
    let within = |site: &str| {
        host.strip_suffix(site)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    if let Some((_, name)) = KNOWN.iter().find(|(site, _)| within(site)) {
        return Some((*name).into());
    }
    let short = host.strip_prefix("www.").unwrap_or(&host);
    browser.then(|| short.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_site_is_told_by_its_own_name() {
        let named = |address| name(address, false);
        let spotify = Some("Spotify".to_owned());
        assert_eq!(named("https://open.spotify.com/lyrics"), spotify);
        assert_eq!(named("https://Open.Spotify.com:443/track/1?a=b"), spotify);
        let youtube = |address| name(address, true).unwrap();
        assert_eq!(youtube("https://www.youtube.com/watch?v=1"), "YouTube");
        assert_eq!(youtube("https://m.youtube.com/watch?v=1"), "YouTube");
        assert_eq!(youtube("https://music.youtube.com/"), "YouTube Music");
    }

    #[test]
    fn a_site_never_borrows_the_name_of_another() {
        let told = |address| name(address, true).unwrap();
        assert_eq!(
            told("https://netflix.com.example.org/a"),
            "netflix.com.example.org"
        );
        assert_eq!(told("https://notspotify.com"), "notspotify.com");
        assert_eq!(told("https://youtube.com@example.org/"), "example.org");
        assert_eq!(told("https://example.org/?at=youtube.com"), "example.org");
    }

    #[test]
    fn an_unknown_address_is_only_told_for_a_browser() {
        assert_eq!(name("https://www.radio.example/live", false), None);
        let radio = name("https://www.radio.example/live", true);
        assert_eq!(radio.as_deref(), Some("radio.example"));
        for address in [
            "",
            "file:///home/song.mp3",
            "https://",
            "https:///a",
            "about:blank",
        ] {
            assert_eq!(name(address, true), None, "{address}");
        }
        assert!(is_browser("Firefox") && !is_browser("Vlc"));
    }
}
