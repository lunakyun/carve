# Dialogs

A dialog is a window with texts, items, inputs and buttons. It works for Java
Edition players.

```
command /shop:
    trigger:
        open dialog titled "&6Shop" to player:
            add text "Pick something nice"
            add item diamond sword with description "Sharp"
            add text input "name" labelled "Your name" with default "x" with max length 32
            add number input "amount" labelled "How many" from 1 to 64 with step 1 with default 1
            add checkbox "gift" labelled "Is it a gift?"
            add choice "color" labelled "Color" from "Red", "Blue" and "Green"
            add button "Buy" with tooltip "Costs 5":
                send "You bought %dialog answer "amount"% in %dialog answer "color"%"
            add link button "Website" to "https://example.com"
            add button "Close"
```

## The first line

```
open dialog titled "x" to player:
show a new dialog titled "x" to player:
open dialog titled "x" with 3 columns to player:
open dialog titled "x" that can't be closed with escape to player:
```

`named` and `with title` work like `titled`. With no buttons the dialog has one
`Close` button. Buttons are in 2 columns when there is more than one.

## Parts

| Line | What it adds |
| --- | --- |
| `add text "x"` | a text |
| `add item <item> [with description "x"]` | an item, with its name, lore and enchantments |
| `add text input "key" labelled "x" [with default "x"] [with max length 32]` | a text field |
| `add number input "key" labelled "x" from 1 to 64 [with step 1] [with default 1]` | a slider |
| `add checkbox "key" labelled "x" [checked]` | a checkbox |
| `add choice "key" labelled "x" from "a", "b" and "c"` | a choice; `from {list::*}` works too |
| `add button "x" [with tooltip "x"][:]` | a button; the lines below it run on click |
| `add link button "x" to "https://..."` | a button that opens a web page |

- Texts and items are shown first, then inputs, then buttons.
- `labeled` works like `labelled`. Color codes work in all texts.
- A key has only letters, digits and `_`.
- A number input with whole bounds moves in steps of 1 and starts at the first
  number, unless you say otherwise.
- You can use `if` and `loop` in the dialog section.

## Button code

The code under a button runs later, when the player clicks. `player` is the one
who clicked. It gets a copy of the local variables as they were when the button
was added. It does not see `loop-value`, command arguments or other event
values: put them in a local variable first.

```
loop "home", "shop" and "arena":
    set {_place} to loop-value
    add button "%{_place}%":
        send "You picked %{_place}%"
```

`stop` ends the button's code. `return` and `cancel event` are not allowed there.

## Answers

| Value | Gives |
| --- | --- |
| `dialog answer "key"` | text, a number, a boolean, or the chosen option's text |
| `answer "key"` | the same, only in button code and `on dialog click` |
| `dialog button` | the text of the clicked button, without colors |
| `dialog click id` | the id of the click |

A missing or bad answer is not set.

## `on dialog click`

```
on dialog click:
    if dialog button is "Buy":
        if player doesn't have permission "shop.buy":
            cancel event
```

It runs before the button's code. `cancel event` stops that code. It also runs
for clicks with ids that Carve did not make (for example from a datapack
dialog). There `dialog button` and `dialog click id` are that id, and there are
no answers.

## Close

```
close dialog of player
close player's dialog
```

## What a click can't do

The client is not trusted.

- A click counts once, only for the player the dialog was opened for.
- A new dialog, `close dialog`, leaving and reloading forget the old one.
- Only inputs the dialog has are read. Text is cut to its max length, numbers
  are kept in their range, and a choice must be one of the options.

Text answers are typed by the player. Take care if you put them in a command.

## Bedrock players

Bedrock has no dialogs. A Bedrock player gets the nearest form, and the same
button code and answers work.

| The dialog has | Bedrock shows |
| --- | --- |
| inputs | a custom form: text fields, sliders, toggles and dropdowns |
| two buttons and a text, no inputs | a yes/no (modal) form |
| anything else | a list of buttons |

- A custom form has one `Submit` button. With one dialog button, Submit runs
  it. With more, an `Action` dropdown picks which. `Close` and `Cancel` buttons
  without code are left out: the form's X does that.
- Closing a form runs nothing.
- A link button sends the address in chat. In a custom form the address is
  shown as text.
- Items are shown as text (amount and name).
- Tooltips, `with N columns`, `without escape`, item icons and `close dialog`
  don't exist on Bedrock. The server log says so once.
- A number input without a step moves in 1/100 of its range.

Use `if player is on bedrock:` (or `player is a bedrock player`) to tell the
players apart.

## Limits

- A Java client version Carve does not know gets nothing, and the server log
  names the script line.
- One player per `open` line. To show it to everyone, put it in
  `loop all players:`.
- At most 64 texts and items, 32 inputs, 64 buttons and 64 options.
- Right after joining, a client may still be loading. If a dialog from
  `on join` does not show, add `wait 1 second` first.
