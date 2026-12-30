# Health and food

Health, max health, healing and damage are counted in **hearts**, like in
Skript. A full bar is 10, and half a heart is 0.5.

::: warning Carve 0.4.2 and older counted 20 for a full bar
Halve the health and damage numbers of a script written for those versions:
`set health of player to 20` is now `set health of player to 10`, and
`if damage > 6` is now `if damage > 3`.
:::

Health goes from 0 to the player's max health (10 by default).
Food level is 0 to 20. Saturation is 0 to 20.
Values outside the range are cut to the nearest limit.
Health that reaches 0 kills the player.

## Reading

| Expression | Type |
|---|---|
| `health of %player%`, `%player%'s health` | number |
| `max health of %player%`, `%player%'s max health` | number |
| `food level of %player%`, `hunger of %player%` (and `'s` forms) | number |
| `saturation of %player%`, `%player%'s saturation` | number |

```
if food level of player < 6:
    send "You are hungry."
```

## Changing

Every one of these works for health, max health, food level (or `hunger`)
and saturation. The `'s` form works too, like `set player's health to 2.5`.

```
set health of player to 5
add 2 to health of player
remove 2 from food level of player
set max health of player to 20
set saturation of player to 5
```

Lowering max health also lowers current health if needed.

## Effects

| Pattern | What it does |
|---|---|
| `heal %player%` | Full health. |
| `heal %player% by %number%` | Adds that many hearts, up to the max. |
| `damage %player% by %number%` | Takes that many hearts (generic damage). Armor and effects can lower it. The word `hearts` after the number is optional. |
| `kill %player%` | Kills the player. |
| `feed %player%` | Food level and saturation to 20. |
| `feed %player% by %number%` | Adds to the food level. |

## Numbers that are not in hearts

These keep the game's own numbers, where one heart is 2:

- `heal amount` in `on heal` (Skript does the same).
- Attributes, such as `max health attribute of player`, and the
  `attack damage` and `max health` of a [custom item](custom-items.md).
- The `player_health` [placeholder](../placeholders.md).
- `event-damage` in `on vehicle damage`: a boat has no hearts.

## Not supported

- Healing or damage reasons and causes.
- Fractional food level (it is rounded).
