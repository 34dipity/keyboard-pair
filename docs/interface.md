# Choose a keyboard and enter the code

## Select a keyboard

Open one resizable [window](https://developer.gnome.org/hig/patterns/containers/windows.html) from the [app menu](https://specifications.freedesktop.org/desktop-entry-spec/latest/recognized-keys.html).
Use a [keyboard icon](https://developer.gnome.org/hig/guidelines/app-icons.html) and the name Keyboard Pairing.
Keep the device list and controls in one column so that [narrow windows](https://developer.gnome.org/hig/guidelines/adaptive.html) can wrap text and scroll vertically.
Use the [viewport width](https://docs.gtk.org/gtk4/property.Adjustment.page-size.html) to stack actions below labels when the width falls below 464 pixels.
The app uses 464 pixels because the [layout tests](../src/window/tests.rs) check that the slot name and action fit side by side at that width with enlarged text.

Show REALFORCE slots first in the [list](https://developer.gnome.org/hig/patterns/containers/boxed-lists.html).
Include the device name, a short identifier, connection status, and battery level when available.
Offer one [action](https://developer.gnome.org/hig/patterns/controls/buttons.html) per eligible keyboard.
Use Pair for a new keyboard and Connect for a saved keyboard.
Omit both actions for blocked keyboards, connected keyboards, and devices on an inactive adapter.
Follow the [connection state](https://bluez.readthedocs.io/en/latest/device-api/) while the list is visible.
When the focused action disappears, move focus to Scan.
Clear the rows when the Bluetooth service stops.
Keep a scan failure visible until the user can retry.
Keep Scan available to refresh the list.

Use short [labels](https://developer.gnome.org/hig/guidelines/writing-style.html) and give each action a descriptive [name for screen readers](https://developer.gnome.org/hig/guidelines/accessibility.html).
Include the action, keyboard name, and short identifier in the name that the screen reader announces.
[GTK 4.14.5](https://github.com/GNOME/gtk/blob/4.14.5/gtk/gtkbutton.c#L792-L807) links the button to its visible caption.
The link [takes precedence](https://github.com/GNOME/gtk/blob/4.14.5/gtk/gtkatcontext.c#L1197-L1230) over the `Label` property.
[Reset the link](https://docs.gtk.org/gtk4/method.Accessible.reset_relation.html) so a screen reader can distinguish buttons with the same caption.
The [window test](../tests/bluez/accessibility.rs) reads the [names of controls](https://gnome.pages.gitlab.gnome.org/at-spi2-core/devel-docs/doc-org.a11y.atspi.Accessible.html) on a private bus.
It checks that Pair and Connect identify the keyboard.

Support [keyboard navigation](https://developer.gnome.org/hig/guidelines/keyboard.html) and a mouse throughout pairing.
Keep focus visible when the list changes.
Use black and white with size and weight to distinguish headings, controls, and the code.

## Code entry

Show the [REALFORCE R3 instructions](https://realforce.co.jp/support/manual/data/R3HA11.pdf) before the user switches keyboards.
Display all six digits from the [BlueZ agent](https://bluez.readthedocs.io/en/latest/agent-api/) in the same window.
Show the number of digits entered when available.
The count measures input, so a [time estimate](https://developer.gnome.org/hig/patterns/feedback/progress-bars.html) would mislead users.
Clear the code when the prompt ends.
Report the connection state and offer a way to retry on failure.

## Use the terminal

Follow the [Command Line Interface Guidelines](https://clig.dev/#the-basics) for help, output, and error messages.
Send results to standard output and instructions to standard error.
Require a terminal for code entry to keep codes out of redirected output.
Update one line during entry and erase the line when the prompt ends.
