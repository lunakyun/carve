//! The scripts in `examples/`. The plugin writes them, disabled, into a scripts
//! folder it has just created.

macro_rules! examples {
    ($($name:literal),* $(,)?) => {
        /// (name, source)
        pub const EXAMPLES: &[(&str, &str)] =
            &[$(($name, include_str!(concat!("../../../examples/", $name, ".carve")))),*];
    };
}

examples!(
    "bank",
    "chat-filter",
    "chat-games",
    "dialog",
    "custom-items",
    "economy",
    "gui-shop",
    "heal",
    "homes",
    "join-counter",
    "kit",
    "leaderboard",
    "pvp",
    "waypoints",
    "welcome",
);

/// File name and text of each example. The `-` keeps it from loading.
pub fn starter_files() -> impl Iterator<Item = (String, String)> {
    EXAMPLES.iter().map(|(name, src)| {
        let src = src.replace("\r\n", "\n");
        (
            format!("-{name}.carve"),
            format!(
                "# Example, turned off by the - in the file name. Turn it on: /carve enable {name}\n{src}"
            ),
        )
    })
}
