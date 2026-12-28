# Entity and display values

```
set {_e} to last spawned entity
set age of {_e} to -24000                 # a baby
add 2 to entity size of {_slime}
make {_creeper} charged                   # or: not charged
set owner of {_wolf} to player            # delete owner of {_wolf}
set pickup delay of {_item} to 2 seconds
set item inside of {_item} to emerald

set billboard of {_d} to center
set view range of {_d} to 2
set shadow radius of {_d} to 1
set shadow strength of {_d} to 0.5
set glow color override of {_d} to "red"
set brightness override of {_d} to 15     # block light override, sky light override
set display translation of {_d} to vector(0, 1, 0)
set interpolation delay of {_d} to 1 tick
set interpolation duration of {_d} to 10 ticks
set teleport duration of {_d} to 10 ticks
```

- A value the entity does not have logs a warning with the script and line.
- Entity size is for slimes and magma cubes. Owner and tamer are for wolves
  and cats.
- Pickup delay is at most 255 ticks.
- A light override always has both halves. Setting one on a display without an
  override gives the other the same value.
