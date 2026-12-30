# Damage sources, components, config nodes and item values

## Damage sources

In `on damage`, `damage source` (or `event-damage source`) is the source of
the hit:

```
on damage:
    set {_s} to damage source
    send "%damage type of {_s}% exhaustion %food exhaustion of {_s}%" to console
    if {_s} was indirectly caused:
        send "%causing entity of {_s}% used %direct entity of {_s}%" to console
    if {_s} does scale damage with difficulty:
        send "harder on hard" to console
```

Also `responsible entity of`, `damage location of` and `source location of`.

Build your own and hurt something with it:

```
command /zap:
    trigger:
        set {_s} to a custom damage source:
            set the damage type to magic
        damage player by 3 hearts using {_s}
```

Inside the section you can also set `the causing entity`, `the direct entity`
and `the damage location`, and `created damage source` is the source being
built.

**Limit:** Pumpkin only lets a plugin choose the damage *type* of a hit.
The entities and location of a custom source can be read back from the value,
but the game does not see them.
