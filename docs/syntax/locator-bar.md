# Locator bar waypoints

Java Edition 26.4.1 only. Bedrock players get nothing.

A waypoint is a marker on one player's locator bar, above the hotbar. Only that
player sees it.

```
show waypoint "home" at {_loc} to player
show waypoint "shop" at location(10, 64, -20) to player coloured red
show waypoint "boss" at {_loc} to player with icon "bowtie"
remove waypoint "home" from player
clear waypoints of player
```

- Showing a waypoint with the same name again moves or changes it.
- The color is a color name or `"#rrggbb"`. Without one the client picks.
- The icon is a waypoint style: `default`, `bowtie` or one from a resource
  pack (`mypack:flag`).
- A waypoint belongs to the world of its location. It is hidden while the
  player is in another world and comes back when they return. It is sent again
  after a respawn.
- Waypoints are forgotten when the player quits, and are not saved.
- A player can have 64 waypoints.

The server sends nothing if a player has turned the locator bar off in their
game.

## What does not work

Pumpkin does not put players on the locator bar. So `hide player from locator
bar`, `show player on locator bar` and `locator bar range of player` would do
nothing, and Carve gives a load error for them.
