# Economy

Carve has its own economy, so money scripts written for Skript with Vault
work without another plugin. Every player has a balance, a number that
starts at 0. Balances are kept by player UUID in `carve.redb` (table
`balances`), so they stay across restarts and offline players have one too.

## Reading

| Expression | Type |
|---|---|
| `%player%'s balance`, `balance of %player%` | number |
| `%player%'s money`, `money of %player%` | number |

The condition `%player% has [at least] %number% money` (and `doesn't have`)
compares the balance.

```
send "You have $%player's balance%"
if player's balance is greater than 100:
    send "You can buy this."
if balance of arg-1 < 50:
    send "%arg-1% is broke."
```

## Changing

| Pattern | What it does |
|---|---|
| `set %player%'s balance to %number%` | Sets the balance. |
| `add %number% to %player%'s balance` | Adds to it. |
| `remove %number% from %player%'s balance`, `subtract %number% from ...` | Takes from it. |
| `reset %player%'s balance` (also `delete`, `clear`) | Sets it back to 0. |

Every pattern also takes `money` for `balance`, and `balance of %player%`
for `%player%'s balance`.

```
command /pay <offline player> <number>:
    trigger:
        if player's balance < arg-2:
            send "You don't have that much."
            stop
        remove arg-2 from player's balance
        add arg-2 to arg-1's balance
        send "Paid %arg-2% to %arg-1%."

command /baltop:
    trigger:
        loop all offline players:
            send "%loop-offline player%: %loop-offline player's balance%"
```

## Offline players

A balance belongs to a UUID, so `arg-1` as an `<offline player>`,
`loop-offline player`, or a player kept in a variable all work while the
player is offline. An `<offline player>` name Carve has seen join before gets
that player's real UUID. A name that never joined gets the offline-mode UUID
of the name (see [popular syntax](./popular-syntax#loops)), which is a
different account from the one that player gets when they join on an
online-mode server.

## Limits

- A balance never goes below 0: `remove 50 from player's balance` at 20 leaves 0.
  Check the balance first if a payment must not go through.
- The highest balance is 1,000,000,000,000,000 (10^15).
- At most 100,000 players have a balance. A balance at 0 doesn't count.
  Giving a new player money past that stops the script with an error.
- Setting a balance to something that is not a number (`1 / 0`) stops the
  script with an error.
- Changes are saved with the variables: 5 seconds after the first change, and
  right away on reload and stop.
- No Vault API: other plugins can't read or change Carve balances. To share
  balances with other plugins, use PVault.

For the other plugins Carve works with, see [other plugins](../plugins).

## PVault

[PVault](https://github.com/vyPal/PVault) is a plugin that keeps one economy
for the whole server. Set where Carve reads and writes balances in
`plugins/data/carve/config.sk` (written on the first start, read again on
`/carve reload`; see [Admin](../admin)):

```
economy: carve
```

| Value | Balances |
| --- | --- |
| `carve` | Carve's own (the default) |
| `pvault` | PVault. Without it, a script that uses money stops with `PVault is not loaded` |
| `auto` | PVault when it is installed, else Carve's own |

Any other value is reported in the log and counts as `carve`.

With PVault every line above works the same and reads or changes the PVault
account, also for offline players. The differences:

- Amounts are rounded to the currency's digits (`fraction_digits` in PVault).
- Removing more than the player has stops the script with `not enough money`.
  Nothing changes. Check first with `if player has at least 50 money:`.
- A negative amount stops the script with an error.
- Carve's saved balances are not copied to PVault.
- With `auto`, once PVault has answered it stays the economy until a restart,
  so balances never switch back on their own.
