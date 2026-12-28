# Jukebox

Put music discs into jukeboxes, take them out and check them.

```
set {_box} to targeted block of player
play music disc "cat" at {_box}
insert music disc creator music box into {_box}
if jukebox at {_box} is playing:
    send "now playing %disc in {_box}%" to player
eject disc from {_box}
```

Rules:

- The block must be a jukebox. If it is not, the script logs an error.
- A disc is named `cat`, `"cat"`, `"music_disc_cat"` or with a disc item in a
  variable. An unknown name in the script is a load error.
- Putting a disc in drops the old one out on top. `eject disc` does the same.
- `disc in {_box}` is the disc item, or nothing.
- To play a song to one player only, use the sound:
  `play sound "music_disc.cat" to player`.

The server has no plugin event for a disc going in or out, so Carve has none.
Skript and SkBee have no jukebox syntax; this wording is Carve's own.
