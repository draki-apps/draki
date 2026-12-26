use std::collections::BTreeMap;

/// Parsed URL location consisting of a normalized pathname, sorted query map, and optional hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub pathname: String,
    pub query: BTreeMap<String, String>,
    pub hash: Option<String>,
}

impl Location {
    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        let (before_hash, hash) = match trimmed.split_once('#') {
            Some((left, right)) => (left, Some(right.to_string())),
            None => (trimmed, None),
        };
        let (raw_path, raw_query) = match before_hash.split_once('?') {
            Some((left, right)) => (left, right),
            None => (before_hash, ""),
        };
        let normalized = raw_path.trim_end_matches('/');
        let pathname = if normalized.is_empty() {
            "/".to_string()
        } else {
            normalized.to_string()
        };
        let mut query = BTreeMap::new();
        if !raw_query.is_empty() {
            for pair in raw_query.split('&') {
                if pair.is_empty() {
                    continue;
                }
                match pair.split_once('=') {
                    Some((k, v)) => {
                        query.insert(k.to_string(), v.to_string());
                    }
                    None => {
                        query.insert(pair.to_string(), String::new());
                    }
                }
            }
        }
        Self {
            pathname,
            query,
            hash,
        }
    }

    pub fn pathname(&self) -> &str {
        &self.pathname
    }

    pub fn query(&self, key: &str) -> Option<&str> {
        self.query.get(key).map(String::as_str)
    }

    pub fn hash(&self) -> Option<&str> {
        self.hash.as_deref()
    }

    pub fn starts_with(&self, prefix: &str) -> bool {
        let p = prefix.trim_end_matches('/');
        if p.is_empty() {
            return true;
        }
        self.pathname == p || self.pathname.starts_with(&format!("{p}/"))
    }

    pub fn to_url(&self) -> String {
        let mut out = self.pathname.clone();
        if !self.query.is_empty() {
            out.push('?');
            for (idx, (k, v)) in self.query.iter().enumerate() {
                if idx > 0 {
                    out.push('&');
                }
                out.push_str(k);
                if !v.is_empty() {
                    out.push('=');
                    out.push_str(v);
                }
            }
        }
        if let Some(hash) = &self.hash {
            out.push('#');
            out.push_str(hash);
        }
        out
    }
}

/// Trait implemented by compiler-generated app `Route` enums so [`Router`] stays target- and app-agnostic.
pub trait DrakiRoute: Sized {
    fn match_pathname(pathname: &str) -> Option<Self>;
    fn to_pathname(&self) -> String;
}

/// Navigation commands handled by the host application shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouterMessage {
    Push(Location),
    Replace(Location),
    Back,
    Forward,
    Jump(usize),
}

/// Browser-like linear history stack supporting push, replace, back, and forward navigation.
#[derive(Debug, Clone)]
pub struct Router {
    history: Vec<Location>,
    cursor: usize,
}

impl Router {
    pub fn new(initial: Location) -> Self {
        Self {
            history: vec![initial],
            cursor: 0,
        }
    }

    pub fn current(&self) -> &Location {
        &self.history[self.cursor]
    }

    pub fn current_route<R: DrakiRoute>(&self) -> Option<R> {
        R::match_pathname(self.pathname())
    }

    pub fn pathname(&self) -> &str {
        self.current().pathname()
    }

    pub fn query(&self, key: &str) -> Option<&str> {
        self.current().query(key)
    }

    pub fn hash(&self) -> Option<&str> {
        self.current().hash()
    }

    pub fn starts_with(&self, prefix: &str) -> bool {
        self.current().starts_with(prefix)
    }

    pub fn depth(&self) -> usize {
        self.cursor + 1
    }

    pub fn history(&self) -> &[Location] {
        &self.history
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn can_go_back(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.history.len()
    }

    pub fn push(&mut self, location: Location) -> bool {
        if self.current() == &location {
            return false;
        }
        self.history.truncate(self.cursor + 1);
        self.history.push(location);
        self.cursor += 1;
        true
    }

    pub fn replace(&mut self, location: Location) -> bool {
        if self.current() == &location {
            return false;
        }
        self.history[self.cursor] = location;
        true
    }

    pub fn back(&mut self) -> bool {
        if self.cursor > 0 {
            self.cursor -= 1;
            true
        } else {
            false
        }
    }

    pub fn forward(&mut self) -> bool {
        if self.cursor + 1 < self.history.len() {
            self.cursor += 1;
            true
        } else {
            false
        }
    }

    pub fn jump_to(&mut self, index: usize) -> bool {
        if index < self.history.len() && index != self.cursor {
            self.cursor = index;
            true
        } else {
            false
        }
    }
}

/// Unified event envelope emitted by routed pages and parallel slots.
#[derive(Debug, Clone)]
pub enum RouteEvent<M> {
    Local(M),
    Router(RouterMessage),
    Theme(crate::ThemeMessage),
    Noop,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    enum SampleRoute {
        Home,
        Settings(String),
    }

    impl DrakiRoute for SampleRoute {
        fn match_pathname(pathname: &str) -> Option<Self> {
            let trimmed = pathname.trim_matches('/');
            if trimmed.is_empty() {
                return Some(Self::Home);
            }
            let parts: Vec<&str> = trimmed.split('/').collect();
            if parts.len() == 2 && parts[0] == "settings" {
                return Some(Self::Settings(parts[1].to_string()));
            }
            None
        }

        fn to_pathname(&self) -> String {
            match self {
                Self::Home => "/".to_string(),
                Self::Settings(section) => format!("/settings/{section}"),
            }
        }
    }

    #[test]
    fn location_parses_query_hash_and_roundtrips() {
        let loc = Location::parse(" /settings/general/?b=2&a=1&flag#top ");
        assert_eq!(loc.pathname(), "/settings/general");
        assert_eq!(loc.query("a"), Some("1"));
        assert_eq!(loc.query("b"), Some("2"));
        assert_eq!(loc.query("flag"), Some(""));
        assert_eq!(loc.hash(), Some("top"));
        assert!(loc.starts_with("/"));
        assert!(loc.starts_with("/settings"));
        assert!(!loc.starts_with("/set"));
        assert_eq!(loc.to_url(), "/settings/general?a=1&b=2&flag#top");

        assert_eq!(Location::parse("/").pathname(), "/");
        assert_eq!(Location::parse("").pathname(), "/");
        assert_eq!(Location::parse("///?").pathname(), "/");
        let query_only = Location::parse("?k=a=b#sec");
        assert_eq!(query_only.pathname(), "/");
        assert_eq!(query_only.query("k"), Some("a=b"));
        assert_eq!(query_only.hash(), Some("sec"));
    }

    #[test]
    fn router_history_stack_truncation_and_generic_route_matching() {
        let mut router = Router::new(Location::parse("/"));
        assert_eq!(router.depth(), 1);
        assert!(!router.can_go_back());
        assert!(!router.can_go_forward());
        assert!(!router.back());
        assert_eq!(router.current_route::<SampleRoute>(), Some(SampleRoute::Home));

        // Pushing or replacing with the same location is a no-op.
        assert!(!router.push(Location::parse("/")));
        assert!(!router.replace(Location::parse("/")));
        assert!(router.push(Location::parse("/settings/profile?tab=bio")));
        assert_eq!(router.depth(), 2);
        assert!(router.can_go_back());
        assert_eq!(
            router.current_route::<SampleRoute>(),
            Some(SampleRoute::Settings("profile".to_string()))
        );
        assert_eq!(router.query("tab"), Some("bio"));

        // Replace keeps depth and updates current entry.
        assert!(router.replace(Location::parse("/settings/security")));
        assert_eq!(router.depth(), 2);
        assert_eq!(router.pathname(), "/settings/security");

        // Back / forward navigation.
        assert!(router.back());
        assert_eq!(router.pathname(), "/");
        assert!(router.can_go_forward());
        assert!(router.forward());
        assert_eq!(router.pathname(), "/settings/security");
        assert!(!router.forward());

        // Pushing after back truncates forward history; unknown path yields None.
        assert!(router.back());
        assert!(router.can_go_forward());
        assert!(router.push(Location::parse("/unknown")));
        assert!(!router.can_go_forward());
        assert_eq!(router.depth(), 2);
        assert_eq!(router.current_route::<SampleRoute>(), None);
    }

    #[test]
    fn router_history_cursor_and_jump_to() {
        let mut router = Router::new(Location::parse("/"));
        assert_eq!(router.cursor(), 0);
        assert_eq!(router.history().len(), 1);
        assert_eq!(router.history()[0].pathname(), "/");

        assert!(router.push(Location::parse("/settings/profile")));
        assert!(router.push(Location::parse("/settings/billing?plan=pro")));
        assert_eq!(router.cursor(), 2);
        assert_eq!(router.history().len(), 3);

        // Jumping to the current index or out-of-bounds returns false.
        assert!(!router.jump_to(2));
        assert!(!router.jump_to(3));
        assert!(!router.jump_to(99));
        assert_eq!(router.cursor(), 2);

        // Valid backward and forward time-travel jumps.
        assert!(router.jump_to(0));
        assert_eq!(router.cursor(), 0);
        assert_eq!(router.pathname(), "/");
        assert!(!router.can_go_back());
        assert!(router.can_go_forward());

        assert!(router.jump_to(2));
        assert_eq!(router.cursor(), 2);
        assert_eq!(router.pathname(), "/settings/billing");
        assert_eq!(router.query("plan"), Some("pro"));
        assert!(router.can_go_back());
        assert!(!router.can_go_forward());

        // Jump variant roundtrip check.
        assert_eq!(RouterMessage::Jump(1), RouterMessage::Jump(1));
    }
}
