//! An application's own menus for its toplevel: the tree the menu bar
//! shows, and the wire it travels over (`xaqu_appmenu_v1`).
//!
//! The tree is what a program hands to
//! [`crate::window::Window::set_menu`]; what the user picks comes back
//! with [`crate::window::Window::take_menu_picks`].

/// At most this many menus in one tree.
pub const MAX_MENUS: usize = 16;

/// At most this many entries in one tree.
pub const MAX_ENTRIES: usize = 256;

/// At most this many bytes in a label or a shortcut.
pub const MAX_LABEL: usize = 128;

/// `add_item`'s flag: the item can be picked.
const ENABLED: u32 = 1;

/// `add_item`'s flag: the item shows a check mark.
const CHECKED: u32 = 2;

/// The menus of one window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tree {
    /// The menus, left to right.
    pub menus: Vec<Menu>,
}

/// One title in the bar and what drops below it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    /// The title.
    pub label: String,
    /// What drops below it, top to bottom.
    pub entries: Vec<Entry>,
}

/// A row of a dropped menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Something to pick.
    Item(Item),
    /// A separator.
    Line,
}

/// Something to pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// What the compositor sends back when it is picked.
    pub id: u32,
    /// The words.
    pub label: String,
    /// The shortcut shown on the right, empty for none.
    pub keys: String,
    /// Whether it can be picked.
    pub enabled: bool,
    /// Whether it shows a check mark.
    pub checked: bool,
}

impl Item {
    /// An enabled, unchecked item without a shortcut.
    #[must_use]
    pub fn new(id: u32, label: &str) -> Self {
        Self {
            id,
            label: label.to_owned(),
            keys: String::new(),
            enabled: true,
            checked: false,
        }
    }

    /// The same item showing `keys`.
    #[must_use]
    pub fn with_keys(mut self, keys: &str) -> Self {
        self.keys = keys.to_owned();
        self
    }

    /// The same item, checked or not.
    #[must_use]
    pub fn with_check(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// The same item, enabled or not.
    #[must_use]
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The flags the wire carries this item with.
    fn flags(&self) -> u32 {
        (if self.enabled { ENABLED } else { 0 }) | (if self.checked { CHECKED } else { 0 })
    }
}

impl Tree {
    /// Whether `id` is an enabled item, the only kind that may be picked.
    #[must_use]
    pub fn has(&self, id: u32) -> bool {
        self.menus
            .iter()
            .flat_map(|menu| &menu.entries)
            .any(|entry| matches!(entry, Entry::Item(item) if item.id == id && item.enabled))
    }

    /// Whether there is nothing to show.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.menus.is_empty()
    }
}

/// The window and its tree back from the compositor's `appmenu` answer:
/// `None` for `none` or anything malformed.
#[must_use]
pub fn from_text(text: &str) -> Option<(u64, Tree)> {
    let mut lines = text.lines();
    let address = lines.next()?.strip_prefix("window\t0x")?;
    let address = u64::from_str_radix(address, 16).ok()?;
    let mut tree = Tree::default();
    let mut entries = 0usize;
    for line in lines {
        let mut fields = line.split('\t');
        match fields.next()? {
            "menu" => {
                let label = fields.next()?;
                if tree.menus.len() >= MAX_MENUS
                    || label.is_empty()
                    || label.len() > MAX_LABEL
                    || label.chars().any(char::is_control)
                {
                    return None;
                }
                tree.menus.push(Menu {
                    label: label.to_owned(),
                    entries: Vec::new(),
                });
            }
            "item" => {
                let id = fields.next()?.parse().ok()?;
                let flags = fields.next()?.parse::<u32>().ok()?;
                let label = fields.next()?;
                let keys = fields.next().unwrap_or_default();
                let menu = tree.menus.last_mut()?;
                if entries >= MAX_ENTRIES {
                    return None;
                }
                entries += 1;
                menu.entries.push(Entry::Item(Item {
                    id,
                    label: label.to_owned(),
                    keys: keys.to_owned(),
                    enabled: flags & ENABLED != 0,
                    checked: flags & CHECKED != 0,
                }));
            }
            "line" => {
                let menu = tree.menus.last_mut()?;
                if entries >= MAX_ENTRIES {
                    return None;
                }
                entries += 1;
                menu.entries.push(Entry::Line);
            }
            _ => return None,
        }
    }
    Some((address, tree))
}

/// The menus of one toplevel, through `xaqu_appmenu_v1`.
#[cfg(feature = "wayland")]
#[derive(Debug)]
pub struct Menus {
    /// The menu object of this toplevel.
    object: compositor_toolkit::ObjectId,
}

#[cfg(feature = "wayland")]
impl Menus {
    /// The menus of `toplevel`, when the compositor offers the manager.
    #[must_use]
    pub fn bind(
        client: &mut compositor_toolkit::Client,
        toplevel: compositor_toolkit::ObjectId,
    ) -> Option<Self> {
        use compositor_toolkit::protocol::appmenu::{
            self as protocol, xaqu_appmenu_manager_v1 as manager,
        };
        let (bound, _) = client
            .bind(&protocol::XAQU_APPMENU_MANAGER_V1, 1, None)
            .ok()?;
        let made = client.new_object(&protocol::XAQU_APPMENU_V1, 1);
        client
            .request(
                bound,
                manager::request::GET_MENU,
                &[
                    compositor_toolkit::Value::NewId(made),
                    compositor_toolkit::Value::Object(toplevel),
                ],
            )
            .ok()?;
        Some(Self { object: made })
    }

    /// Whether an event came on this window's menu object.
    #[must_use]
    pub fn owns(&self, object: compositor_toolkit::ObjectId) -> bool {
        object == self.object
    }

    /// The item the user picked, when the event was one.
    #[must_use]
    pub fn picked(
        &self,
        object: compositor_toolkit::ObjectId,
        opcode: u16,
        args: &[compositor_toolkit::Value],
    ) -> Option<u32> {
        use compositor_toolkit::protocol::appmenu::xaqu_appmenu_v1 as wire;
        if object != self.object || opcode != wire::event::ACTIVATED {
            return None;
        }
        args.first().and_then(compositor_toolkit::Value::as_uint)
    }

    /// The tree the menu bar shows, sent to the compositor.
    ///
    /// # Errors
    ///
    /// The compositor refused the tree.
    pub fn set(
        &mut self,
        client: &mut compositor_toolkit::Client,
        tree: &Tree,
    ) -> Result<(), compositor_toolkit::Error> {
        use compositor_toolkit::protocol::appmenu::xaqu_appmenu_v1 as wire;
        for menu in &tree.menus {
            client.request(
                self.object,
                wire::request::ADD_MENU,
                &[compositor_toolkit::Value::Str(Some(menu.label.clone()))],
            )?;
            for entry in &menu.entries {
                match entry {
                    Entry::Item(item) => {
                        client.request(
                            self.object,
                            wire::request::ADD_ITEM,
                            &[
                                compositor_toolkit::Value::Uint(item.id),
                                compositor_toolkit::Value::Str(Some(item.label.clone())),
                                compositor_toolkit::Value::Str(Some(item.keys.clone())),
                                compositor_toolkit::Value::Uint(item.flags()),
                            ],
                        )?;
                    }
                    Entry::Line => {
                        client.request(self.object, wire::request::ADD_SEPARATOR, &[])?;
                    }
                }
            }
        }
        client.request(self.object, wire::request::COMMIT, &[])?;
        let _ = client.flush();
        Ok(())
    }
}
