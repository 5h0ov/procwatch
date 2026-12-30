# Customizing

![Settings with the theme swatches](images/settings.png)

Everything here is in **Settings** (bottom of the sidebar) and is saved as you change it.

## Themes

Pick a swatch under **Appearance → Theme**:

- **System** (follows Windows' light or dark mode), **Dark** and **Light**.
- Editor themes: GitHub Dark, One Dark, Dracula, Nord, Monokai, Solarized Dark, Gruvbox Dark,
  Catppuccin Mocha, Tokyo Night, GitHub Light, Solarized Light, Gruvbox Light and Catppuccin Latte.

## Background and transparency

**Background** sets what's behind the window's panels:

- **Opaque**: a normal solid window.
- **Clear**: see-through, set by the **Transparency** slider. At 100% there's no background at all, so
  text can be hard to read over a bright window.
- **Blur** and **Acrylic** (blur tinted with the theme), where your version of Windows supports
  them.
- **Glass**: whatever is behind the window, blurred but in its own colours (Acrylic mutes them),
  with cards drawn as clear panels. **Tinted glass** adds your theme's accent colour, and
  **Frosted glass** is milkier with a fine grain around the cards. They work with every theme,
  where Acrylic is supported. A thin layer of the theme's colour always stays. If text is hard to
  read over a bright window, lower the transparency.

![The Overview page with the Frosted glass background](images/frosted.png)

## Arranging cards

▶ [Watch: swapping, moving and resizing cards (10 s video)](demos/arrange.mp4)

On Overview, the hardware pages, Sensors and Power, every card is a tile you can move and resize.
While you drag a card, thin bars show the gaps it can go into:

- Drop it on another card (the card lights up): the two swap places, each place keeping its size.
- Drop it on a bar (the bar lights up): it moves into that gap, between cards or at a row's end; a
  bar across the whole board starts a new row there.
- Let go anywhere else, or press Esc, and nothing moves.
- Drag the gap between cards to resize them.
- Ctrl+Z undoes a swap or resize; Ctrl+Y (or Ctrl+Shift+Z) redoes it.

Layouts are saved. All GPU pages share one layout, as do all disk pages and all network pages.

**Appearance → Reset layout** puts every page's cards, charts and table columns back where they
started.

## Columns

Choose, reorder and resize columns in any table; see [Columns](processes.md#columns).

## Other settings

- **Units:** memory in MB/GB or MiB/GiB; temperature in °C or °F; network in bits (Kbps, Mbps) or
  bytes (KB/s, MB/s).
- **Refresh every:** 0.5, 1, 2 or 5 seconds. Slower uses less power.
- **Keep app history:** 7, 30 or 90 days, or forever (about 20 KB a day). Takes effect the next
  time procwatch starts.
- **Startup and tray:** start procwatch when you sign in, start minimised, and keep it running in
  the tray when you close the window. See [Using procwatch instead of Task Manager](task-manager.md).
- **Task Manager:** open procwatch instead of Task Manager.
- **Ending tasks:** ask before ending a task.
- **Permissions:** restart as administrator, always start as administrator.
- **About:** version, licence, and the data folder with an **Open** button.

## Reset everything

**Appearance → Reset all settings** puts every option, theme, column and card layout back to how
procwatch starts. App history and recordings are kept.

Settings are stored in `%APPDATA%\procwatch\config\settings.toml`.
