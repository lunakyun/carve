# Server links and transfer

Java Edition 26.4.1 only. Bedrock players get nothing.

## Server links

Server links are the buttons in the player's pause menu.

```
add server link "Discord" to "https://discord.gg/example"
add server link bug report to "https://example.com/bugs"
add server link "Your page" to "https://example.com/me" for player
remove server link "Discord"
remove server link "Your page" for player
clear server links
clear server links for player
```

The vanilla types have their own translated names: `bug report`,
`community guidelines`, `support`, `status`, `feedback`, `community`,
`website`, `forums`, `news` and `announcements`.

Only `http://` and `https://` links work. A list holds 32 links.

### How the lists work

Carve keeps one list for everyone and one for each player.

- A player sees everyone's links and then their own. Their own link with the
  same name replaces the shared one.
- The client has one list, so every change sends the whole list again. It
  replaces what was there, including the links from the server's own config
  (`pumpkin.toml`). Add those in a script too if you want to keep them.
- `clear server links` removes both kinds. `clear server links for player`
  removes only that player's own links.
- A player who joins gets the list. A player's own links are forgotten when
  they quit.
- The lists are not saved. Add your links in `on load`.

## Transfer

Send a player to another server. That server must accept transfers
(`accepts-transfers` in vanilla).

```
transfer player to "play.example.com"
transfer player to "play.example.com" on port 25566
connect player to server "play.example.com"
```

The address must be a host name or an IP address, and the port 1 to 65535.

::: warning
Don't use an address that another player typed. Anyone could send a player to a
server that pretends to be yours.
:::

### `on player transfer`

```
on player transfer:
    broadcast "%player% moves to %transfer host%:%transfer port%"
```

It runs before the player leaves, for a transfer by a script or by the server.
`cancel event` stops the transfer.

Carve can't tell whether a player who joins came from a transfer: the plugin
API has no such value, so `player was transferred` is a load error.

## Cookies

A cookie is a small value the player's client keeps and gives to the next
server it is transferred to.

```
set cookie "rank" of player to "vip"
request cookie "rank" from player

on cookie receive:
    if cookie key is "rank":
        send "Your cookie says %cookie value%" to player
```

`on player transfer` and `on cookie receive` added by `/carve reload` need a
server restart.

The client forgets cookies when the player closes the game or joins from the
server list. A key uses `a-z`, `0-9`, `_ . / -`. A value holds 5120 bytes.
`on cookie receive` runs only for a key a script asked that player for. When the
client has no such cookie, `cookie value` is not set.

::: warning
The client can answer anything. Don't trust a cookie for money or ranks.
:::
