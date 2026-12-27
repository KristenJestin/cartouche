use cartouche_library::Error;
use ureq::http::Uri;
use ureq::http::uri::Scheme;

/// Where a server is: its scheme, its host and its port, and nothing else.
#[derive(Clone, PartialEq, Eq)]
pub struct Address {
    encrypted: bool,
    /// `host` or `host:port`, in lower case.
    authority: String,
}

impl Address {
    /// As the player types it. Without a scheme it is an encrypted one: `http://` is never a guess.
    pub fn parse(typed: &str) -> Result<Address, Error> {
        let wrong = Error::Nonsense("this is not the address of a server");
        let typed = typed.trim();
        let whole = if typed.contains("://") {
            typed.to_owned()
        } else {
            format!("https://{typed}")
        };
        let uri: Uri = whole.parse().map_err(|_| wrong.clone())?;
        let encrypted = match uri.scheme() {
            Some(scheme) if *scheme == Scheme::HTTPS => true,
            Some(scheme) if *scheme == Scheme::HTTP => false,
            _ => return Err(wrong),
        };
        let authority = uri.authority().ok_or(wrong.clone())?.as_str();
        // "https://games.example@other.example" is a trap, and a password has no place here.
        if authority.contains('@') || uri.host().is_none_or(str::is_empty) {
            return Err(wrong);
        }
        Ok(Address {
            encrypted,
            authority: authority.to_ascii_lowercase(),
        })
    }

    pub fn is_encrypted(&self) -> bool {
        self.encrypted
    }

    pub fn as_text(&self) -> String {
        let scheme = if self.encrypted { "https" } else { "http" };
        format!("{scheme}://{}", self.authority)
    }

    /// Whether going from here to `other` is only the same host asking for encryption.
    pub fn is_encrypted_by(&self, other: &Address) -> bool {
        !self.encrypted && other.encrypted && self.host() == other.host()
    }

    fn host(&self) -> &str {
        match self.authority.rsplit_once(':') {
            // The colons of "[::1]" are not the one before a port.
            Some((host, port)) if !port.contains(']') => host,
            _ => &self.authority,
        }
    }

    /// The address of something on this server. A `path` the server gave cannot lead elsewhere.
    pub fn join(&self, path: &str) -> Result<String, Error> {
        let (place, query) = path.split_once('?').unwrap_or((path, ""));
        let leaves = |part: &str| part == ".." || part == ".";
        if !path.starts_with('/') || path.contains('\\') || place.split('/').any(leaves) {
            return Err(Error::Nonsense("a path that leads elsewhere"));
        }
        let mut whole = self.as_text();
        encode(&mut whole, place, b"/%");
        if !query.is_empty() {
            whole.push('?');
            encode(&mut whole, query, b"=&%");
        }
        Ok(whole)
    }
}

/// Keeps the letters, the digits and what `kept` says; the rest becomes `%XX`.
fn encode(into: &mut String, text: &str, kept: &[u8]) {
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) || kept.contains(&byte) {
            into.push(byte as char);
        } else {
            into.push_str(&format!("%{byte:02X}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(typed: &str) -> Address {
        Address::parse(typed).ok().unwrap()
    }

    #[test]
    fn an_address_is_read_as_the_player_types_it() {
        for (typed, read) in [
            ("games.example", "https://games.example"),
            (" http://Games.example:8080/ ", "http://games.example:8080"),
            ("https://games.example/login?x=1", "https://games.example"),
            ("http://[::1]:8080", "http://[::1]:8080"),
        ] {
            assert_eq!(address(typed).as_text(), read);
        }
        for wrong in [
            "",
            "ftp://a.example",
            "https://",
            "a b",
            "https://a@b.example",
        ] {
            assert!(Address::parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn it_says_whether_the_connection_is_encrypted() {
        assert!(address("games.example").is_encrypted());
        assert!(!address("http://games.example").is_encrypted());
    }

    #[test]
    fn only_the_same_host_may_ask_for_encryption() {
        let plain = address("http://games.example:8080");
        assert!(plain.is_encrypted_by(&address("https://games.example")));
        assert!(!plain.is_encrypted_by(&address("https://other.example")));
        assert!(!plain.is_encrypted_by(&address("http://games.example")));
        assert!(!address("https://games.example").is_encrypted_by(&plain));
    }

    #[test]
    fn a_path_given_by_the_server_stays_on_it() {
        let server = address("games.example");
        assert_eq!(
            server
                .join("/covers/a b.png?ts=2026-01-02 03:04:05+00:00")
                .unwrap(),
            "https://games.example/covers/a%20b.png?ts=2026-01-02%2003%3A04%3A05%2B00%3A00"
        );
        assert_eq!(
            server.join("//other.example/a").unwrap(),
            "https://games.example//other.example/a"
        );
        for elsewhere in [
            "https://other.example/",
            "@other.example",
            "/../a",
            "/a\\b",
            "",
        ] {
            assert!(server.join(elsewhere).is_err(), "{elsewhere}");
        }
    }
}
