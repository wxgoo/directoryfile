# Mechanics of the original, and what Directory File uses

This file lists the *rules and numbers* found inside the original program, and says for each
one where it came from. Every row is one of three kinds:

* **observed** – the text or number was read straight out of the program file.
* **derived** – worked out from several observed facts (not a guess, but one step away).
* **estimated** – my own pick, used because no value could be found in the program.
  A row is only marked *estimated* after a real search was made for the real value, and the
  search is described in section 10.

"Function address" means the address of the routine (a named block of code) that the evidence
points at. Where the evidence is a **string**, the string's address is given and the routine that
uses it. Addresses are virtual addresses inside `dopus.exe` (PE, image base `0x140000000`).

The original is a command-driven program: nearly every setting and action also exists as a
typed keyword. That keyword table turned out to be the single richest source, so many rows
quote it.

---

## 1. Window and panes

| Rule | Value | Source | Kind |
|---|---|---|---|
| Two file displays, side by side, can be switched on/off | `DUAL/K[On,Off,Toggle,Horiz,Vert,ToggleLayout,Source,Dest,Right,Left,Remember]` | string `0x141831000`, used by `sub_14000fbe0` (ref at `0x140010616`) | observed |
| Each display can hold a "view pane" (second list inside one display) | `VIEWPANE/K[On,Off,Toggle,Horiz,Vert,ToggleLayout]` | same string | observed |
| Vertical/horizontal split and a stored split size | `DUAL…[Horiz,Vert]`, `DUALSIZE/K`, `VIEWPANESIZE/K` | same string | observed |
| Which side has focus is a first-class setting | `SOURCE/K[Left,Right,Focus,Toggle]`, `DEST/K[…]`, `FOCUS/K[Left,Right,Source,Dest,Tree,…]` | same string | observed |
| A left folder tree exists and can be locked | `TREE/K[On,Off,Toggle,Left,Right,Dual,Source,Dest]`, `TREELOCK/K`, `FOLDERTREESIZE/K` | same string | observed |
| Default: dual on or off, and split fraction | **not found** | see §10 | unknown |
| Directory File: default split at 50 %, draggable between 15 % and 85 % | 0.5, clamped 0.15–0.85 | my own UI choice | estimated |

Directory File shows two panes with a draggable splitter, a left tree panel and an "active side"
indicator (the accent line above the active pane), matching the rules above. It does not have a
second "view pane inside one display".

## 2. View modes

`VIEW/K[…]` in the keyword table gives the list of display modes:

```
LargeIcons, SmallIcons, List, Details, Power, Thumbnails, Tiles, Cycle
```

* **observed** – string `0x141831000`, used by `sub_14000fbe0`.
* `Cycle` means one command can step through the modes in that order – **derived**.
* Thumbnails are a real mode with their own options: `THUMBNAILLABELS/K[On,Off,Toggle]`,
  `VIEWPANESHELLTHUMBS/K`, `THUMBNAILRATINGS/K`, `SAVEFORMAT/…thumbsize` – **observed**, same string.

Directory File implements: Details, List, Icons, Tiles, Thumbnails.
**Gap, and it is a real difference:** the original has 7 modes including *LargeIcons*,
*SmallIcons* and *Power*; Directory File folds large/small icons into one Icons mode with a fixed tile
size and has no Power mode (Power = preview panel beside the list).

## 3. Sorting

| Rule | Value | Source | Kind |
|---|---|---|---|
| Sort column is a named field | `SORTBY/K[!sort]`; examples `Set SORTBY=name`, `Set SORTBY=+modified`, `Set SORTBY=+datetaken` | string `0x141831000`; `Set SORTBY=name` at `0x141845818` used by `sub_1400116a0` (ref `0x1400247d6`) | observed |
| Second sort column | a leading `+` adds a further key (`+modified`, `+datetaken`) | same strings | derived |
| Direction is separate and can be toggled | `SORTREVERSE/K[On,Off,Toggle,ToggleSmart]`; `Set SORTREVERSE=toggle` | string `0x141831000`; `0x14183e1b8` used by `sub_140ba8090` | observed |
| Numbers compare as numbers, not text | `SORTNUMERIC/K[On,Off,Toggle]`; literal `sortnumeric` | string `0x141831000`; `0x141839d20` used by `sub_140b284e0` | observed |
| Compare word by word | `SORTWORDS/K[On,Off,Toggle]` | string `0x141831000` | observed |
| Where folders go | `SORTORDER/K[Folders,Files,Mixed,Cycle]`, plus `GROUPFOLDERSATTOP/K` and `KEEPFOLDERSALPHA/K` | string `0x141831000` | observed |
| Extension handled separately when sorting by name | `sortnameexttogether`, `SORTNAMEEXTSEPARATELY/K` | strings `0x14181d220`, `0x141831000` | observed |
| Sort state is held in named objects | `SortOrder`, `SortOrderIndex` | strings `0x141814810` (used by `sub_1407f1230`), `0x1417a3bb0` (used by `sub_140096040`) | observed |
| Natural (digit-run) comparison rule itself | no code found that shows the comparison | see §10 | unknown |
| Directory File: digit runs compared by value, leading zeros ignored | e.g. `img2 < img10` | my own implementation choice | estimated |
| Directory File: folders stay above files in both directions | `folders_first`, on by default | follows `SORTORDER=Folders`; the *default* value is not known | estimated |

Directory File offers Name / Size / Type / Modified, ascending or descending, with a numeric toggle
and a folders-first toggle, which covers the observed settings without the multi-key sorting.

## 4. Size and date columns

There are **six** size-ish columns, in three pairs (bytes / KB / auto), for items and for folder
totals:

```
size, sizekb, sizeauto, disksize, disksizekb, disksizeauto
```

* **observed** – column names read from a bundled sample script at string `0x141849d60`
  (it walks `clickData.func.sourcetab.format.columns` and matches on those names).
* That same script **replaces one size column with the next when the Size header is clicked**
  (`Set COLUMNSREMOVE=size COLUMNSADD=sizeauto(...)`) – **observed**, same string.
  So clicking the Size heading steps through the *format* of the number as well as the sort.
  Directory File does this too: on a column already sorted by size, a click cycles
  `Tab.size_fmt` (bytes → auto → KB → bytes).
* `CALCFOLDERSIZES/K[all,local,fixed,selected,off,toggle,skipjunctions]` – **observed**,
  string `0x141831000`. Folder byte totals are a separate on-demand command, not always-on.
* `AUTOSIZECOLUMNS/O[<source>,dest,left,right,both,focus,widest,col:,override]` –
  **observed**, same string.
* The unit words: only the literal `bytes` exists as a string (`0x1417d8a80`, used by
  `sub_140008c50`, `sub_1407dcef0`, `sub_1407dd9c0`, `sub_1407efda0`). No `KB`/`MB`/`GB` unit
  strings were found in the file's data sections – **observed absence** (see §10).
* **Divisor and decimal places: unknown in the original.** No formatting routine was located, so
  Directory File's rule is my own: **estimated** – divide by 1024 repeatedly, show `bytes`, `KB`, `MB`,
  `GB`, `TB`, with **1 decimal below 10 units and 2 decimals from 10 up**
  (`model::format_size_auto`); the exact `bytes` figure carries `,` thousands separators
  (`model::format_size`). Clicking the **Size** heading when the list is already sorted by size
  **steps the number format** the way the observed script does: bytes → auto → whole kilobytes →
  bytes (`Tab.size_fmt`, drawn by `model::format_size_column`).
* Directories always show an empty size until their size is calculated – **derived** from
  `CALCFOLDERSIZES` being an explicit command.
* Dates: `SHOWSECONDS/K[On,Off,Toggle]` and `SHOWMILLIS/K[On,Off,Toggle]` –
  **observed**, string `0x141831000`. Default format string not found; Directory File shows
  `YYYY-MM-DD HH:MM` – **estimated** (seconds are off by default, which matches `SHOWSECONDS`
  existing as an opt-in).

## 5. Filtering and what is hidden

| Rule | Value | Source | Kind |
|---|---|---|---|
| A quick filter box narrows the current list | `QUICKFILTER=VIEWFILTER/O[<pattern>,!prev,!clear]` | string `0x141831000` | observed |
| Quick-filter behaviours are flags | `QUICKFILTERFLAGS/O[…showfiles,showdirs,hidefiles,hidedirs,disable,flatviewon,flatviewoff,regexpon,regexpoff,ignorediacriticson,…anywordon,…partialon,…evalon,…]` | same string | observed |
| Clearing it is its own command | `QUICKFILTERCLEAR/S` | same string | observed |
| Hidden/system items are a toggle, with global vs local variants | `showhidden` (in the filter argument list), `HIDESYSTEMFILES/K`, `GLOBALHIDEHIDDEN/K`, `GLOBALHIDEHIDENAME/O` | same string | observed |
| Directory File: hidden = Windows attribute bit `0x2`, system bit `0x4`; names starting with `.` elsewhere | `FILE_ATTRIBUTE_HIDDEN \| FILE_ATTRIBUTE_SYSTEM` | Windows API constants, `model::metadata_hidden_str` | derived |
| Directory File: filter = space-separated words joined by AND, `*` and `?` wildcards, applied to the name only | all words must match | my own rule; the original's flags are richer | estimated |

## 6. Tabs and history

* `Go BACK`, `Go FORWARD`, `Go UP`, `Go CURRENT` exist as command names – **observed**,
  3 matches in evidence `ev_e500865b…` (string search for `^Go (BACK|FORWARD|UP|CURRENT)$`).
  So history is two-directional plus a parent step, exactly as Directory File does it.
* Tab count limit: **not found** (no string or routine limiting tabs). Directory File has no limit and
  always keeps one tab open – **estimated** (i.e. my choice).
* Directory File: going back then navigating forward throws away the forward entries – **estimated**,
  the usual rule for this kind of history, not read from the original.

## 7. File operations

* Copy / move / delete / rename all exist as commands, with many variants –
  **observed**: `^(Copy|Move) [A-Z]` → 81 matches (`ev_daf4c35d…`), `^Delete [A-Z]` → 15 matches
  (`ev_4b018940…`), `^Rename ` → 13 matches (`ev_a1dffdec…`).
* A paste-in-place conflict choice (skip / replace / rename) is a normal prompt in this class of
  tool; the original's exact three buttons were **not** found as strings. Directory File shows
  Replace / Skip Existing / Keep Both – **estimated**.
* Directory File's "keep both" name is `name (2).ext`, counting up – **estimated** (my own rule).
* Operations run on background threads with a progress bar and a Cancel button. The original has
  a jobs bar – **observed**: `JOBSBAR/K[On,Off,Toggle]`, string `0x141831000`.

## 8. Thumbnails

* Thumbnails come from the operating system's shell thumbnail service, with a cache and retries –
  **observed**: log format strings `"%s: GetShellThumbnailImage(%s) ICON %s, took %lu ms\r\n"`,
  `"… THUMB retrying\r\n"`, `"… THUMB kludging\r\n"`, `"… WTS_E_FAILEDEXTRACTION, checking for
  symlinks\r\n"` used by `sub_141211200`; `"%s: Thumbnail from cache\r\n"` and
  `"%s: GetThumbnailFromPlugin %s"` used by `sub_141213bb0`.
* **Derived:** thumbnails are produced lazily (start / take / cache), may fail and be retried.
* Thumbnail box size and cache size: **not found** (`SAVEFORMAT/…thumbsize` shows the value is a
  setting, but no default was located). Directory File decodes images itself, caps a source file at
  32 MB, and shrinks to 160×160 – **estimated**.

## 9. Status bar

* The status area is switchable and has several layouts –
  **observed**: `STATUSBAR/K[On,Off,Toggle]`,
  `STATUSBARSTYLE/K[Single,Dual,Independent,IndependentSame,Bottom,NoBottom,Glass,NoGlass]`,
  string `0x141831000`.
* The words `items` / `Items` are real status strings – **observed**:
  `items` at `0x1417db720` used by `sub_140384ae0`, `sub_1407efda0`, `sub_140a695b0`;
  `Items` at `0x141813840`; `ItemsView::Header` at `0x1417d42f0`, `ItemsView::ListView` at
  `0x1417d4688` – so the list control is an `ItemsView` with a header row.
* The exact count sentence (e.g. "12 folders, 340 files") was **not** found as a string –
  Directory File's wording is **estimated** (my own), counting the visible list and showing the
  selected items' total size on the right.

## 10. Things I looked for and did not find

Absence is not proof: each of these was searched for, in the file's stored strings and
(where noted) in the routine list, and nothing was found.

| Wanted | What I searched | Result |
|---|---|---|
| Size unit divisor / decimals | regex `%.*[KMGT]B` → 25 hits, all unrelated noise (`ev_4243432b…`); regex `^(KB\|MB\|GB\|TB\|bytes\| B)$` → 1 hit, only `bytes` (`ev_caad4647…`) | not found |
| Keyboard shortcut table | regex `^Ctrl\+[A-Z]` → 0 hits (`ev_3e454974…`) | not found; hotkeys are probably stored in resources or user settings, not plain strings |
| Default sort column and direction | no default-value string; only the *names* of sort fields were found | not found |
| Natural-sort comparison code | searched for `__cdecl …Sort…(`, `dirbuf sort.cpp`, `__cdecl DirBuf::` (`ev_cd964641…`, `ev_ca17baf7…`, `ev_95ee5973…`); the assertion strings name a source file and classes, but no comparison routine was reached | not found |
| Default dual-pane on/off, split fraction | only the setting names were found | not found |
| Default view mode | only the mode list was found | not found |
| Tab limit | no string or routine | not found |
| Status-bar count sentence | searched `^(items\|Items\|item selected\|%1!ld! items)` → 7 hits, all bare words (`ev_84900e1a…`) | not found |
| Original source paths | `C:\Work\opus\…` → 0 hits (`ev_e307f2f1…`), `opus\[a-z ]+\.cpp` → 0 hits (`ev_cce3591e…`) | not found |
| A German or French word list inside the program | `Deutsch` → 1 hit, the sample folder name "Neue Deutsche Welle" (`ev_2e63cf1a…`); `Français` → 0 hits (`ev_da84572d…`); `Language` → 86 hits, all about loading a language library (`ev_082c9f92…`) | not found: the translated words are not stored in the program |
| Toolbar button images and sizes | this is a size of picture, not a string; no setting name for toolbar button size was found among the strings searched | not found, so Directory File's toolbar sizes are marked estimated |

## 11. Deliberate differences

* Name, wording and icons are original ("Directory File", drawn vector icons, short invented sample
  text). No file names, logos or long text from the original are copied.
* No scripting language, no FTP, no file-format plugins, no viewer pane, no 7 view modes.
* Everything runs in one process with no external configuration files; settings live only for
  the session.
* **Text and Chinese characters.** The original ships no letter shapes of its own: its default
  interface font is `Segoe UI` – **observed**, string `0x14180bca0`, used by `sub_1406c43b0` at
  `0x1406c43de` – and every area takes its font from a setting (`fontfiledisplay` `0x1417f99a0`,
  `fontfoldertabs` `0x1417fa820`, `fontstatusbar` `0x1417fa940`, `fontdialogs` `0x1417fa9c0`),
  which is why it can show Chinese: you pick a font that has the letters. There is also an
  `InstallFont` routine (`0x14180ef30`, `sub_140734930`) and `Copy INSTALLFONT=user`
  (`0x14180f138`, `sub_140737e80`) for adding fonts. So **support for 中文 is a property of the
  operating system's fonts, not of the program** – **derived** from those strings.
  Directory File does the same, with no settings screen: it loads `Segoe UI` for Latin text and then
  the first Chinese-capable system font it finds (`msyh.ttc`, `msyh.ttf`, `simsun.ttc`,
  `simhei.ttf`, `Deng.ttf`, `msjh.ttc`) as a *fallback*, so English keeps its normal look and
  only characters the Latin font lacks come from the other one (`app::build_fonts`). If no such
  font is found, a short message says so instead of silently drawing empty boxes. The test
  `a_system_font_can_draw_chinese` asks egui's own font machinery whether `中文文件夹 报告 第1章`
  can be drawn.

## 12. Interface wording, the toolbar, and redrawing after a change

* **The original's words are not inside the program.** They come from a *language library* loaded
  at run time – **observed** in strings: `LanguageStr` `0x1417cff80`, `HasLanguage` `0x1417e57e0`,
  `LanguageCheck` `0x141861b0`, `ChangeLanguage` `0x1418623e0`, `changelanguage.xml` `0x1418617d8`,
  `Language pack could not be loaded!` `0x141861b30`, `Unable to open language library`
  `0x1417dc220`, `English language library, Copyright ` `0x14187dea0`, the setting
  `user_interface:language` `0x14185db30` and `language_map` `0x14185c788` (`ev_082c9f92…`).
  There is even a translation editor (`Submitting language changes...`, `0x1417dad50`). A command
  changes it too: `LANGUAGE/K/P` in the keyword table `0x141831000`, and the `FOLDER` command
  takes `LANGUAGE/K` (`0x141861ec0`). German and French words are **not** in the file's strings
  (`Deutsch` → 1 hit, a sample folder name "Neue Deutsche Welle" `0x1418e6560`; `Français` →
  0 hits, `ev_2e63cf1a…`, `ev_da84572d…`), which fits a loadable library rather than built-in
  translations.
* **What Directory File does instead.** It keeps one table in `src/lang.rs`: every visible phrase is a
  single row holding its Chinese and English text side by side, and a switch in the 语言 menu (or
  `--lang en` on the command line) changes which column is read. Two tests hold the table
  together: `every_phrase_exists_in_both_languages` fails if a phrase is missing a translation,
  and `the_two_languages_are_not_the_same_text` fails if a row was copied and never translated
  (only the words "Chinese" and "English" may match). The chosen language is remembered for the
  session only, because Directory File writes no settings file.
* **Toolbar buttons are words, not pictures.** The original's toolbar is built from its own button
  images, which are not copied here; Directory File draws a word on each button instead, sized from the
  measured width of that word (at least 46 px wide, 34 px tall, 22 px of side padding), and the
  whole row sits in a horizontal scroll area so a narrow window can never hide a button. A chosen
  view mode, dual-pane and hidden-files button stay highlighted while they are on.
* **The list redraws itself after a change.** Renaming a file, or making a new folder, changes
  what is on disk but not what the tab has in memory, so the tab has to read the folder again.
  Directory File now asks for that itself: both panes reload after a rename (the other one may be
  showing the same folder), and the new-folder dialog no longer loses its refresh request while
  closing. Proven by `panel::tests::reload_shows_a_renamed_file_under_its_new_name` and
  `panel::tests::reload_shows_a_newly_created_folder`, which use a real folder in the temp
  directory, rename / create a file in it, read the tab again and check the names.
* **The two red lines.** They were egui's warning that one widget used a name another widget had
  already used in the same frame – here two file lists and the folder tree each let egui pick an
  automatic name, and with two panes on screen the names collided. egui answers by drawing its
  warning text and a red outline round the guilty area. Each list now carries its own name
  (`id_salt("details")`, `id_salt("grid")`, `id_salt("tree")`). How that was checked: the older
  picture of the home folder, kept as `shots/before-scrollfix.png`, has red warning text in rows
  130–169 and a red box down both sides of the pane; the new picture of the same folder,
  `shots/now.png`, has no red pixel at all (`tools/find_red.py`).

## 13. Choosing a drive, and the look of the window

* **Drives come from Windows, not from a list in the program.** The original asks the system: the
  names `GetLogicalDrives` (`0x141bf1f84`), `GetLogicalDriveStringsW` (`0x141bf2556`),
  `GetDiskFreeSpaceExW` (`0x141bf1fc0`) and `GetDiskFreeSpaceW` (`0x141bf1fd6`) are in its
  `.rdata` - **observed** (`ev_f84c6ed0...`, `ev_30cf3ade...`). Which of its routines calls them
  was not followed, so exactly where its drive letters appear is still **unknown**. Directory File
  does the same thing in `src/drives.rs`: `GetLogicalDrives` for the letters, `GetDriveTypeW` for
  the kind (fixed, removable, network, CD, RAM) and `GetDiskFreeSpaceExW` for free and total
  space, so the list is always whatever that machine really has.
* **Each pane can pick its own drive.** A small `C:` button now sits at the left of every pane's
  path bar. It opens the computer's drives - each with a coloured dot for its kind and a line
  such as `C:  120.4 GB free of 465.8 GB` - and picking one sends **that pane** there, leaving the
  other pane alone (`ui::drive_picker`, pushing the existing `Action::Navigate`). "This computer"
  is the last row. Four tests cover the machinery rather than the click:
  `a_windows_path_knows_its_drive`, `the_drives_list_is_never_empty_and_is_sorted`,
  `the_drive_holding_the_temp_folder_is_in_the_list` and
  `a_drive_describes_itself_with_and_without_space_figures`.
* **Each pane carries its own navigation buttons.** Back, forward, up, home and refresh are
  drawn as small icons at the far left of each pane's path bar, then the drive letter, then the
  path - the order the two later pictures show (`picture-2.png`, a 233 x 34 strip with five
  ~14 px glyphs in a row, beside `picture-3.png`, a 323 x 29 bar holding the path field; both
  measured with `tools/pic_groups.py`). Each button acts on *its own* pane (`Action::Back(index)`,
  `Forward`, `Up`, `Navigate(index, home)` and `Refresh` - the same actions the top toolbar
  already used, so nothing new had to be invented). A button that cannot work yet is drawn in
  grey rather than hidden, so the row keeps its shape and the arrows are still findable: at the
  first frame both panes are at the home folder with no history, so back and forward are grey
  until the first jump. Their shape is Directory File's own (`src/icons.rs`), not the original's
  artwork.
* **The look, measured against the attached picture.** `attachments/picture-1.png` is 1443 x 135
  px - a horizontal strip of a window, not the whole window - so its colours and bands can be
  copied but not its layout. Measured with `tools/pic_report.py`: `#F0F0F0` is 67.5 % of the
  pixels, `#E0E0E0` 9.2 % (the light-grey boxes), `#A0A0A0` 4.0 % (borders and grey marks); a dim
  `#808080` placeholder sits in the path field (row 50, `tools/pic_rows.py`), and a 27 px tall
  light-blue `#90D0F0` band with `#B0D0F0` edges runs near the top (column x=700, y=4..31,
  `tools/pic_runs.py`). Directory File now uses those greys: `#F0F0F0` for the window and both panes,
  `#E4E4E4` for the tab strip, `#E9E9E9` for the column header, `#6090C0` for a selected row or a
  chosen button (white text on it), `#C0E0F0` under the pointer, `#3070B0` as the accent, with
  `#D0D0D0` / `#C4C4C4` borders. All of these are **estimated**: a picture cannot say which part
  of a program a colour belongs to, so the mapping is a judgement and every row says so in
  `mechanics.json`.
* **What was deliberately not copied.** The blue band. The strip does not say what the band is -
  its own toolbar, an address bar, or the header of the active pane - so Directory File keeps a neutral
  `#F0F0F0` toolbar and uses the blue only for what is *on*: a chosen view mode, a selected file.
  Its word buttons stay 34 px tall rather than the band's 27 px, because 34 px keeps a word
  readable and the band's role is unproven. No artwork of the original is used either: buttons
  are words and every icon is drawn by `src/icons.rs`.

## 14. Changing the columns, and renaming in place

Both features come from two more strips of the original, `attachments/picture-4.png` (1727 x 44)
and `attachments/picture-5.png` (677 x 709), measured with `tools/pic_top.py`,
`tools/pic_head.py` and `tools/find_colour.py`.

* **What the pictures show - observed.** picture-4 is a heading row: a white band along its top
  (the cells) with `#E0E0E0` and `#C4C4C4` between them - 852 pixels of exact `#C4C4C4`, in a
  band x=18..1726 y=0..34 plus a run x=578..1633 - which is what headings with a rule between
  the columns look like. picture-5 is a whole pane: 1076 distinct colours, `#F0F0F0` 48.8 %,
  `#FFFFFF` 32.1 % (the rows), about 1 % `#000000` (the text), i.e. a long list of small names.
* **What they do not show - unknown.** Neither strip contains a pointer, so nothing in them says
  a divider can be *dragged*; and nothing in picture-5 singles out one row as being edited, so
  where the rename happens is a judgement about what such a list is for, not a measurement. Both
  features are therefore **estimated** in `mechanics.json`, and each row's `source` says why.
* **Dragging a divider.** Each of the three dividers in the details heading is now a 6 px band
  (`src/ui.rs`, the loop over `x_size`, `x_type` and `x_mod`). The pointer becomes a left-right
  arrow over it, dragging moves that one boundary, and a double-click puts that column back to
  the width Directory File starts with. The four widths live in the pane's tab (`Tab::cols`,
  `src/columns.rs`), so they survive opening another folder and the two panes keep their own
  separately. Nothing can be squeezed away: the name keeps 90 px, size and type 48 px, the date
  column 78 px (`columns::MIN_NAME`, `MIN_MID`, `MIN_LAST`). Four tests check the arithmetic
  (`the_four_columns_fill_the_pane`,
  `dragging_the_first_divider_widens_the_name_but_keeps_a_date_column`,
  `the_middle_divider_trades_width_between_size_and_type` and `a_reset_puts_one_column_back`).
* **How the drawing was checked, not assumed.** The heading dividers sit at x=375..380,
  467..472 and 593..598 in the left pane of `shots/now.png`, and at x=439..444, 531..536 and
  657..662 in `shots/cols.png` - the same window with the left pane's name column set wider
  through the `FILEPILOT_COLS_DEMO=1` self-test switch (`tools/find_vline.py`). The right pane's
  three dividers are at the same x in both pictures, so the width is really per pane and really
  comes from the stored value. What no tool here can do is move a mouse: the drag itself is four
  lines of code and its arithmetic is unit-tested, but a picture cannot prove a hand.
* **Renaming in place.** F2 - or 重命名 in a row's right-click menu - turns the selected name
  into a text field inside the list instead of opening a window. The field is drawn over the name
  it replaces (`ui::rename_field`, using the `Tab::rename_rect` the list records while it lays
  the row out), the name *without* its extension starts out selected so typing keeps `.txt`,
  Enter writes the new name and Escape drops it. Afterwards both panes are re-read, because the
  other pane may be showing the same folder (`Action::CommitRename`), and a name already in use
  is refused with the message the rename window uses. In the icon, tile and thumbnail views
  there is no name column to type into, so those still open the small rename window.
  `shots/rename.png` is the same window with `FILEPILOT_RENAME_DEMO=1`: the name is a white
  field with a 1 px `#D0D0D0` border and its text selected (`#CCE4F7`, 386 px,
  `tools/rect_colours.py`).

## 15. The drive picker moved to the right, and the path strip is gone

The person sent two more strips, `attachments/picture-6.png` (268 x 33) and
`attachments/picture-7.png` (1397 x 72), and asked for two changes: the drive letter that sat on
the left should be chosen on the right instead, and the directory block along the top of a pane
was not wanted.

* **What the strips are - observed, and a correction.** These two are **not** strips of the
  original: they are crops of Directory File's own window. A new tool, `tools/find_crop.py`, slides a
  small picture over a large one and reports how many sampled pixels match; picture-6 lands on
  `shots/now.png` at x=310, y=104 with 82.1 % of samples identical (80.3 % at x=852, the right
  pane's copy). That offset is exactly the old drive button (x 310..362) followed by the start of
  the white path field - the two things the request names. picture-7 is the two panes' tops: a tab
  strip row and a path row per pane, its first column at the left pane's navigation plate, with
  Directory File's own palette (`#E4E4E4` 28.2 %, `#E0E0E0` 5.1 %, plus the `#6090C0` / `#3070B0`
  accents, none of which appear in the original's strips). The `#E8B34D` drive dot in it sits
  193 px left of the same dot in `shots/now.png`, so the folder tree was cropped off on purpose:
  the top of the panes is the subject, not the tree.
* **What changed in the code.** `ui::path_bar` no longer draws a path field or its breadcrumb -
  `ui::breadcrumbs` was deleted with it, because the tab above the list already names the folder
  and the status bar still shows the full path. The drive picker moved from x+4 to the right-hand
  end of the row (62 px wide, 4 px in from the pane's right edge), the quick filter sits to its
  left, and a 26 px pencil left of that still opens the type-a-path box, as does Ctrl+L - so no
  way of getting somewhere was lost. Left to right the row is now: navigation buttons, gap, quick
  filter, pencil, drive picker. Nothing new was added to the keyword table or the language table.
* **How it was checked, not assumed.** In the new `shots/now.png` the band x 312..670 (where the
  path field used to be) holds only the filter's white box (x 479..634, `#FFFFFF`, no run longer
  than 158 px, `tools/rect_colours.py`) and 167 px of empty `#F0F0F0`; the pencil's ink is at
  x 648..660 and the drive button's white box at x 673..737 with its "C:" at x 680..700
  (`tools/pic_view.py`). All five pictures were rewritten from the new code - `now.png` is now
  212,603 bytes against 363,844 before, because a row of text is gone - and `tools/find_red.py`
  finds no red pixels in any of them. Build exit 0, 25 tests pass.
* **What neither strip shows - unknown.** How wide the drive button should be, and what (if
  anything) the empty middle of the row should hold, are Directory File's choices and are marked
  **estimated** in `mechanics.json`. The person's window is wider than the 1280 px self-test, so
  its exact x positions differ from the shots; only the order of the parts is copied.

## 16. The folder row above the buttons is gone, and the drive picker sits beside Refresh

The person sent one more strip, `attachments/picture-8.png` (874 x 81), with the request
"返回前进上方的哪个目录可以不要了，右侧的盘符回到刷新右侧空白处": the directory thing above
返回/前进 (back/forward) can go, and the drive letter at the right goes back into the empty space
just right of the refresh button.

* **What the strip is - observed.** Row by row it holds one white tab 98 px wide with a `#E8B34D`
  folder dot, above a `#E0E0E0` navigation plate 106 px wide, then `#F0F0F0` space, then a white
  157 px box and a white 65 px box at the pane's right end; row 2 is a solid `#D0D0D0` border. Those
  are exactly the parts and widths of Directory File's own row (plate 106, filter 157, drive 65), and
  the palette (`#E4E4E4` strip, `#E0E0E0` plate, `#E8B34D` dot) is Directory File's, so this is a crop of
  Directory File's window and not of the original. Its pane is 861 px wide where the 1280 px self-test
  gives 538, and two panes plus a 199 px tree come to about 1921 px, so the person's window was
  wider than the self-test. `tools/find_crop.py` lands it on `shots/now.png` at x=186, y=74 with
  72.6 % of sampled pixels identical; the rest differs because the sender marked on the picture, and
  **where** those marks are is not known - the tool that would list the marked columns,
  `tools/crop_diff.py`, is broken (it re-runs `find_crop.py` when imported). So "delete the row above
  the buttons" is read from the words, not measured from the marks; the row above the buttons in
  this code is `ui::tab_strip`.
* **What changed.** `ui::draw_pane` now calls `ui::tab_strip` only when `pane.tabs.len() > 1`, so a
  pane holding one folder draws no strip at all - the folder name is still in the status bar, and a
  second tab still brings the strip back, so no tab can become invisible. `ui::path_bar` puts the
  62 px drive picker straight after the five buttons (4 px gap) instead of in the pane's right-hand
  corner, the 26 px pencil follows it, and the 158 px quick filter keeps the right-hand end. The
  caption on `ui::drive_picker` was changed from "at the left of a pane's path bar" to "beside a
  pane's Refresh button". No new `Action` and no new language phrase.
* **A bug the move exposed - observed.** `ui::drive_picker` asked egui's combo box for
  `rect.width() + 160` px, so the drawn button was really 222 px wide and was simply cut off by the
  pane's edge while it sat in the corner. It is now asked for 62 px. Measured in the new
  `shots/now.png` row 90: buttons x 204..309, drive picker x 314..374, pencil ink x 392..395, filter
  x 577..733, pane edge 738..742; the right pane's copies at 746..851, 857..917 and 1119..1275; and
  no `#E4E4E4` band anywhere (rows 76 and 90 are `#F0F0F0` to the pane edge).
* **How it was checked.** Build exit 0 with only the five old `dead_code` warnings, 25 tests pass,
  and every picture was rewritten from the new code - `now.png` 371,091 B, `chinese.png` 158,251 B,
  `english.png` 148,088 B, `rename.png` 371,409 B, `cols.png` 348,377 B (`before-scrollfix.png` is
  kept on purpose) - with `tools/find_red.py` reporting no red pixels in any of them.
* **Still unknown.** Whether the folder tree (文件夹/Folders, x 0..199) is also covered by "the
  directory above the buttons" - the person was asked and has not answered. Whether a pane with two
  or more tabs should lose the strip too, and so lose every way of switching tabs with the mouse.
  And whether the marks on picture-8 point at the same row this turn removed.

## 17. A second click on a file starts renaming it, in every view

The person sent `attachments/picture-9.png` (677 x 709) with two remarks: "重命名能克隆么？"
(can the rename be cloned?) and "面板内文件单击没进入编辑状态" (clicking a file in a pane does not
enter edit state). Both were read as one request: the in-place rename that the two list views
already had should be cloned into the other views, and a click should be able to start it.

* **What the strip is - observed, partly.** It is 677 x 709 and its colours are `#F0F0F0` 48.8 %,
  `#FFFFFF` 32.1 %, `#F3F3F3` 4.2 %, `#000000` 1.0 %, with `#828790` and `#9DB3CA` one-pixel rules
  - the greys a Windows common control draws, and pure black text. It holds none of Directory File's
  own colours (`#6090C0` 0 px, `#E8B34D` 0 px, `#202020` 0 px, `#E0E0E0` 124 px), and
  `tools/find_crop.py` finds no place in `shots/now.png` where more than 60 % of it matches. So it
  is a crop of a native Windows list, not of Directory File - most likely the original's own list. What
  is **not** known is what state it shows: the text in it is about seven pixels tall, which these
  tools cannot read, so no part of the request is taken from its contents, only from the words.
* **What changed in the click.** `ui::click_starts_rename(selected, selection_len, double_clicked)`
  is new and is the whole rule: a plain click starts renaming only when the entry was already
  selected, it is the only selected entry, and the click is not the second half of a double click.
  The first click therefore still just selects, a double click still opens the folder or file, and a
  rename with several files selected still needs F2 or the menu. Both `ui::details_body` and
  `ui::grid_body` call it, so the list and the tiles behave the same.
* **What changed in the views.** Before, `Action::StartRename` in `src/app.rs` looked at the view and,
  for anything but Details or List, re-sent the request as the small `RenameDialog` window. That
  branch is gone: every view now sets `tab.renaming` itself. To make that possible each grid cell
  records where its name is drawn - a tile label beside the icon, a thumbnail or icon label under
  it - in `tab.rename_rect`, and skips drawing the name so the field and the label cannot show
  through each other. `ui::rename_field` was already view-agnostic, so nothing else changed: it is
  the same 1 px `#D0D0D0` field, the same pre-selected name without its extension, Enter to commit
  and Escape to cancel. `Action::StartRename` also clears `tab.rename_rect` first, so a rectangle
  left over from the list view cannot put the field in the wrong place after a view change.
* **How it was checked.** Build exit 0 with only the five old `dead_code` warnings, and 27 tests pass
  (two of them new: `a_second_click_on_the_selected_file_starts_renaming` and
  `a_first_click_a_double_click_or_a_multi_selection_just_selects_or_opens`). A new self-test switch
  `FILEPILOT_GRID_RENAME_DEMO=1` opens the field in the tile view: `shots/rename_grid.png`
  (281,185 B) holds 386 px of `#CCE4F7` - the pre-selected name - at x=249..282, y=111..127, exactly
  the 386 px `shots/rename.png` holds in the list view. The box around it measures `#D0D0D0` 86 px
  (the 1 px field border `tools/rect_colours.py` reports for x=244..299, y=104..133) over 358 px of
  the tile's own `#6090C0` selection, so the field is drawn on top of the label, not beside it. All
  the other pictures were rewritten from this code as well (`now.png` 370,977 B, `chinese.png`
  158,251 B, `english.png` 148,088 B, `rename.png` 371,295 B, `cols.png` 348,335 B), and
  `tools/find_red.py` reports no red pixels in the new one.
* **Still unknown.** The click itself: no picture and no unit test can show that the mouse press
  reaches that branch; only that the rule it uses is right. Whether the original starts the field
  on the second click or has a setting to start it on the first, which cannot be read from
  picture-9. And whether the person meant the first click to start editing, which would make
  selecting a file impossible and was therefore not done.

## 18. Handing the source over as one file

The person asked for the source "packaged". `python tools/pack_src.py` (run from `app/`) walks the
project and writes `app/dist/filepilot-src.zip`: 62 entries, about 445 KB unpacked and 133 KB in the
zip. It holds a short `README.txt` written by the script (how to build, what each module does),
`Cargo.toml` and `Cargo.lock`, the ten `src/*.rs` files, `MECHANICS.md`, `mechanics.json`, the
`sample_zh` folder and the `tools` helpers. Exact sizes and the zip's SHA-256 are printed by
`tools/zip_check.py` on every run, so the copy handed over always names itself.

What is left out, on purpose: `target/` (built output, hundreds of megabytes), `shots/` (what the
program draws - the README's commands make them again), `tools/__pycache__`, `tools/test.out` and
the temporary `tools/patch.json`. Every file that went in is stored with the folder's own layout, so
the zip can be unpacked anywhere and built with `cargo build`.

How it was checked, so the archive is not just a bag of files: `python tools/zip_check.py` tests the
zip's own checksums, confirms the five files a build needs are present, follows every `mod name;`
declaration in the packed source to the file it needs (nine of them, all present - so a forgotten
module cannot hide), and compares the SHA-256 of all 61 packed files with the working folder. All
the same, so the copy cannot differ from the code that builds. That is a check of the contents, not of a build made from the zip: a
build of the unpacked copy was not run, because it would compile a second copy of the crates outside
this folder.

---

## 19. Inline folder expansion, real file icons, and the look pass

**What was asked.** "这个的图标，排版，页面布局，窗口内文件夹方向键折叠下一层，能美化 并实现么" — improve the icons, typography and page layout, and make the folder arrow in the pane fold/unfold the next level.

### In-window folder folding (implemented, not observed)

* **What the old arrow did — observed in the code.** Every folder row in `ui::details_body` drew a `>` / `v` chevron, but clicking it only pushed `Action::ToggleTreeNode`, which flipped an entry in `App::tree_open`. That set is read by the sidebar tree; the file list itself never showed the children, so the arrow looked like it did nothing.
* **What changed.** `Tab` now owns `expanded: HashSet<PathBuf>`, `child_cache: HashMap<PathBuf, Vec<Entry>>` and `rows: Vec<Row>`. `Action::ExpandInPane(pane, path)` toggles a folder in **one** pane; `Tab::toggle_expanded` reads the children once (filtered by the same hidden/system/filter rules, sorted by the pane's current sort), and `Tab::rebuild_rows` flattens visible entries plus expanded children into a display list. Rows carry a depth (0 = folder's own entry, 1+ = revealed child), so the painter indents them and draws a faint guide line. Depth is capped at 8 and each folder contributes at most 400 children, so a symlink loop cannot hang the UI.
* **Cursor, selection and views.** `Tab::entry_at/row_at/row_count/visible_index_of` now index `rows`, and every caller (keyboard cursor, marquee, shift-click, Select All, status bar, both list and grid views) was updated to use them. The same flat list is used by grid views so a cursor index means the same thing in every view.
* **Keyboard.** Plain Right on a collapsed folder expands it; on an open folder or a file it still opens (existing behaviour). Plain Left on an open folder folds it; otherwise it still goes up. Alt+Left/Right remain back/forward.
* **How it was checked.** Two unit tests in `panel.rs` (`expanding_a_folder_shows_its_children_inline_and_collapsing_hides_them`, `reloading_keeps_the_folders_expanded_in_place`) verify row counts, depths and cache behaviour. Two tests in `app.rs` (`inline_expansion_is_per_pane`, `arrow_keys_fold_and_expand_the_selected_folder`) verify that only the clicked pane changes and that the sidebar tree state is separate. `FILEPILOT_EXPAND_DEMO` opens folders before a screenshot; `shots/inline-expanded.png` shows the result with three nested levels. All 84 tests pass.
* **Estimated.** The exact depth cap (8), per-folder child cap (400) and the plain Right/Left key assignment are my own choices; no original setting or shortcut table was found (section 10).

### Icons, typography and layout (beautified — my own design)

* **Icons.** `src/sysicons.rs` was present but never called: real Windows shell icons were therefore never drawn. Fixed a typo that picked the monochrome mask instead of the colour bitmap (`!ii.hbmcolor == 0` → `ii.hbmcolor != 0`) and wired `sysicons::file_icon` into the details/list, tile, icon and thumbnail views through `ui::entry_icon`. The built-in fallback `icons::folder` gained a two-tone body, a raised tab and an open-folder back leaf; `icons::page` uses a cleaner paper colour. All artwork remains either the operating system's own or drawn here.
* **Typography.** Row font 13 → 13.2 px, header 12 → 12.2 px, tree labels 12.5 → 13 px, tab titles 12.5 → 13 px, status 11.5 → 11.8 px; row height 21 → 22.5 px (list 19 → 20), header 23 → 25 px, tree row 20 → 22 px.
* **Page layout.** Cooler greys/blues (`#F3F4F6`, `#F6F7F9`, `#ECEFF3`, `#4A84C4`, `#2E6BAC`), subtle alternating row tint (`#FAFBFC`), a small accent dot on the active pane's status bar, and slightly reduced tree indentation (17 → 16 px).
* **Duplicate widget IDs (bug found in the screenshot).** `shots/baseline.png` had red egui text "First use of widget ID ..." down the sidebar tree: `tree_node` keyed its chevron on the path alone, but the same folder appears more than once (Desktop is a quick-access item and a child of Home). `tree_view` now hands each node a unique counter salt; `tools/find_red.py` reports **no red pixels** in `now.png`, `chinese.png`, `english.png`, `inline-expanded.png` and `beautified.png`.
* **Still unknown.** Whether the original uses real shell icons, inline expansion or these colours at all: no strings for them were found, and the previous reference strips only fixed greys and a toolbar band. Every value in this section is an **estimated** design choice, not a measurement of the original.

---

## 20. Removing the yellow, aligning the folder glyph, and shipping an exe

**What was asked.** "这种黄颜色去掉了么，去掉了帮我打包exe" / "文字后面还是有颜色块" / "看到了，是文件夹图标，应该在文字前面的" / "这样多整齐" — remove the yellow, keep the folder icon in front of the label, align it like the reference screenshot, then package an exe.

* **Two yellows were involved.** The sidebar tree used the built-in `icons::folder` gold (`#FFD472`/`#E5A533`); the file list used the Windows shell folder icon, which is yellow too. `icons::folder` now uses a cool blue-grey (`#C7DDF0`/`#93B9DA`/`#5D87AE`, dim `#DCE3E9`/`#BCC9D4`/`#94A4B2`), and `sysicons::file_icon` returns early for directories so folders everywhere use the built-in glyph. Only files keep their real shell icon.
* **The "block behind the text" was a layout bug, not a fill.** In `details_body` the chevron used `rect.height().max(16.0)` (22.5 px) and the folder glyph was drawn at `left + 5 + indent + arrow_w` (right edge `left + 37 + indent`), while the label was hard-coded at `left + 25 + indent`. The glyph therefore overlapped the first character. Fixed by deriving the label origin from the glyph: `text_x = irect.right() + 4.0`, used for the name galley, its hover rect and the rename field; and by capping the chevron at 16 px. The name width is now computed from `text_x` so long names still elide. Tree nodes already placed their label after `irect.right() + 5.0` and needed no change.
* **Verified.** `shots/aligned.png` (and its zoom) shows arrow → blue-grey folder glyph → label, aligned on every row, with no overlap; 84 tests pass; the release exe runs and saves `shots/release-check.png`.
* **Deliverables.** `dist/FilePilot-exe-win-x64.zip` (3.5 MB) contains `DirectoryFile.exe` (release, 8.2 MB uncompressed) and a short `README.txt`; CRC check OK. `dist/filepilot-src.zip` was regenerated after the edits and matches the source tree byte-for-byte.
* **Build note.** The sandbox's program blacklist blocked `reg.exe` once during the first release build; a retry succeeded. Use `cargo +stable-x86_64-pc-windows-msvc build --release` (the default GNU toolchain lacks `dlltool.exe`).

---

## 21. Five switchable colour themes

**What was asked.** "能不能给几套风格模版" — provide several style templates, selectable inside the app. Chosen: 5 themes (Cool, Dark, Warm, High contrast, macOS), switchable from a menu.

* **Architecture.** `src/theme.rs` defines `Theme` (5 variants) and a `Palette` with 37 colour slots. A process-wide `AtomicUsize` holds the active theme; `theme::current()` returns `&'static Palette`. The old upper-case names in `ui.rs` (`BG_WINDOW`, `TEXT`, …) became functions generated by `theme_colors!` that read the palette, and all call sites were updated to call them. Every inline `Color32::from_rgb(...)` in `ui.rs`/`app.rs` was replaced with a palette field. Drive-type colours stay semantic and are unchanged.
* **Switching.** `View > Theme` lists all five with `selectable_label`; `Action::SetTheme(t)` stores the choice to `%APPDATA%\DirectoryFile\theme.txt`, calls `apply_visuals` (which now also starts from `Visuals::dark()` when appropriate) and repaints. `App::new` loads the saved theme unless `--theme` was passed. `--theme cool|dark|warm|contrast|mac` is a CLI switch for screenshots and does not write the config.
* **Dark theme fixes found while checking screenshots.** The path field, filter box, drive combo and thumbnail cells were hard-coded white; they now use `palette.list_bg`. The built-in folder glyph uses a lighter blue set in the dark theme. `shots/theme-{cool,dark,warm,contrast,mac}.png` all report "no red text at all" from `tools/find_red.py`; 87 tests pass (3 new theme tests).
* **Deliverables.** `dist/FilePilot-exe-win-x64.zip` (3.5 MB) and `dist/filepilot-src.zip` (256 KB) were rebuilt; the source zip matches all 76 packed files byte-for-byte.

---

## 22. Making the macOS theme actually look like macOS

**What was asked.** "感觉苹果mac和冷灰蓝色调差不多，不是我想象的苹果色调啊" — the macOS theme looked too much like Cool grey-blue. The first `mac()` palette only shifted a few greys/blues; it had no Finder-specific visual cues, so at a glance it was indistinguishable from Cool.

* **Root cause.** Both themes used near-identical pale window/sidebar backgrounds, rectangular row highlights and muted blue selection. Five accent hex values cannot communicate "macOS" without the shapes that define Finder.
* **What changed** (all gated behind `theme::is_mac()`, other four themes untouched):
  * Sidebar is now frosted grey (`#E8E8ED`) against a pure-white list (`#FFFFFF`) — Finder's two-tone split, visibly different from Cool's near-uniform grey.
  * Selection is Apple blue (`#007AFF`) drawn as an **inset rounded pill** (`selection_radius() == 5`, 4 px horizontal inset) in both the list and the folder tree; grid tiles get a 7 px radius. On a selected tree node the label and chevron turn white so they stay legible on blue.
  * **Red/yellow/green traffic lights** are drawn at the far left of the menu bar (`traffic_lights()` = `#FF5F57` / `#FEBC2E` / `#28C840`, with a subtle inner gloss); the menu buttons are pushed right by 48 px. A first attempt put `ui.add_space(48.0)` outside `menu::bar`, which produced a stray dark bar because the surrounding layout was vertical; moving the space inside the bar fixed it.
* **Verification.** `shots/theme-mac.png` and `zoom-mac-top.png` show the traffic lights, intact menu text, grey sidebar and rounded blue selection. `tools/find_red.py` gained `--skip-traffic-lights` (ignores x<48, y<24) so the intentional red button is not mistaken for an egui warning; after that all five themes report "no red text at all". Two new tests (`mac_is_visually_distinct_from_cool`, `traffic_lights_are_red_yellow_green`) bring the total to 89, all passing.
* **Deliverables.** `dist/FilePilot-exe-win-x64.zip` (3.5 MB) and `dist/filepilot-src.zip` (259 KB) rebuilt; source zip verified byte-for-byte against the 76 packed files (SHA-256 `7cd7d97d…86fb`).

---

## 23. Replacing the macOS theme with Windows 11

**What was asked.** "把苹果风格换成win11吧，跟冷蓝差别不大" — drop the macOS theme in favour of Windows 11, because the two pale themes looked alike.

* **The real conflict.** Cool grey-blue was itself modelled on Win11's light look, so a second Win11-like palette would just repeat it. The differentiator is the **selection**: Win11 Explorer selects with a *pale-blue bar and dark text* (`sel_active = #CCE6FF`), while Cool uses a saturated blue with white text (`#4A84C4`). The Win11 palette also uses a Mica-grey title bar (`#F3F3F3`), pure-white panes and the Segoe system blue (`#0067C0`) as accent.
* **Renamed throughout.** `Theme::Mac` → `Theme::Win11`, names "苹果/macOS light" → "Win11/Windows 11", `is_mac()` → `is_win11()`, `mac()` → `win11()`, CLI `--theme mac` → `--theme win11`. All five screenshots regenerated; the old `theme-mac.png` and its zooms were removed.
* **Win11-only visuals** (gated behind `is_win11()`, other themes untouched): small 4 px rounded rows / 6 px grid tiles; thin minimise/maximise/close glyphs at the far right of the menu bar (close turns red on hover, but is decorative in this demo). In Win11 the selected list/tree row and selected tool button keep **dark text** on the pale-blue fill — `tool_button` and the two `ink` sites were changed accordingly; egui's own `visuals.selection.bg_fill` stays a saturated system blue so egui-drawn selected widgets keep their white text.
* **Bug fixed along the way.** The window-control spacing was first placed outside `menu::bar`, which (as with the earlier macOS traffic lights) produced a stray dark band because that layout is vertical; it belongs inside the bar.
* **Verification.** 89 tests pass (`win11_selection_is_pale_blue_unlike_cool`, `win11_uses_small_rounded_rows` replaced the two mac tests). All five themes report "no red text at all" (`tools/find_red.py`; its `--skip-traffic-lights` flag is now a no-op kept for compatibility). `shots/theme-win11.png` shows the final look. Cool vs Win11 differ on ~3.6% of pixels.
* **Deliverables.** `dist/FilePilot-exe-win-x64.zip` (3.5 MB) and `dist/filepilot-src.zip` (260 KB) rebuilt; source zip verified byte-for-byte (SHA-256 `23c14773…48fea8`). README and the exe's bundled README now list Windows 11 instead of macOS.

---

## 24. Replacing Windows 11 with Matcha green, and fixing the solid-colour menu blocks

**What was asked.** "win11风格，完蛋了，你自己改合适的吧，跟冷蓝也差不多，换一个吧" — the Win11 theme still looked like Cool, so replace it with something visibly different. The user's screenshot also showed a more serious defect: the open View menu contained several **solid blue bars with no text**.

### Root cause of the blue bars (found in egui's source, not guessed)

`egui::Style::interact_selectable` (egui 0.31 `src/style.rs:310`) does this for a selected item:

```rust
visuals.weak_bg_fill = self.visuals.selection.bg_fill;
visuals.fg_stroke    = self.visuals.selection.stroke;
```

`SelectableLabel` then fills the rect with `weak_bg_fill` and draws the galley with `fg_stroke.color`. `apply_visuals` sets `selection.bg_fill = p.selection_bg` and `selection.stroke = Stroke(1.0, p.accent)`. The retired Win11 palette set **both** `selection_bg` and `accent` to `#0067C0`, so the label ink equalled the background and every selected item (current view mode, current sort, Dual pane, Folder tree) collapsed into a blank blue rectangle. The other four themes happened to have different values, which is why only Win11 broke.

### What changed

* **Fifth theme is now Matcha green** (`Theme::Sage`, "抹茶绿 / Matcha green"). Not another near-white blue: `bg_window = #DFE6D6` (grey-green), `list_bg = #F6F9F1` (off-white with a green cast), `text = #24331D` (ink green), `sel_active = #C3DCAE` (pale leaf green, dark ink), `accent = #3F6B33`. Every colour slot was rewritten; no blue remains. `icons::folder` gained a Sage branch so folder glyphs are leaf-green instead of blue. Cool vs Sage differ on **32.2% of pixels** (the old Cool vs Win11 was ~3.6%).
* **Renamed throughout.** `Theme::Win11` → `Theme::Sage`, `win11()` → `sage()`, `is_win11()` → `is_sage()`, CLI `--theme win11` → `--theme sage`. `selection_radius()` is now 6 for Sage (0 elsewhere); grid tiles 8; tree hover 6. The decorative Win11 minimise/maximise/close glyphs and the 108 px menu-bar spacer were **removed** — they belonged to a theme that no longer exists.
* **Two independent guards against the blue-block bug.**
  1. `apply_visuals` now measures the RGB distance between `selection_bg` and `accent`; if it is under 120 it substitutes `p.text` (on light fills) or white (on dark fills) for the selection stroke, so a bad palette can never again erase a label.
  2. A new unit test `selection_background_is_readable_against_accent_in_every_theme` asserts that distance > 120 for all five themes.
* **Visual proof.** `FILEPILOT_MENU_DEMO=1` draws a stand-in View menu from the same `ui.selectable_label` widgets (several forced selected). `shots/menu-check-sage.png` / `zoom-menu-check.png` show pale-green pills with **dark, fully legible text** — no solid blocks. `shots/menu-check-cool.png` does the same for Cool.
* **Verification.** 90 tests pass (one new regression test; two Win11 tests replaced by `sage_is_green_unlike_cool` and `sage_uses_rounded_rows`). All five `theme-*.png` report "no red text at all". `shots/theme-sage.png` shows the final look; the retired `theme-win11.png` was deleted.
* **Deliverables.** `dist/FilePilot-exe-win-x64.zip` and `dist/filepilot-src.zip` rebuilt from this tree; README and the exe's bundled README now list Matcha green and the new `FILEPILOT_MENU_DEMO` switch.

---

## 25. No console flash on open, and double click finally opens instead of renaming

**What was asked.** "不管打开什么格式的文件，为何都要先打开一个 cmd 窗口，然后 cmd 窗口消失" / "双击文件，绝大部分都是进入文件名编辑状态" / "只有双击文件前面的图标才正常，快速双击就是编辑文件名".

### Why a cmd window appeared

`shell_open()` used `std::process::Command::new("cmd").arg("/C").arg("start").arg("").arg(path).spawn()`. The exe is built with `#![cfg_attr(windows, windows_subsystem = "windows")]`, so it owns no console. `cmd.exe` is a console-subsystem program: Windows creates a new console window for that child process, which flashes and closes as soon as `start` returns. Every file type went through the same helper, so the flash happened for every file.

**Fix.** `shell_open()` now calls Win32 `ShellExecuteW` directly (a raw `extern "system"` FFI linked against `shell32`, the same pattern `sysicons.rs` already uses for `SHGetFileInfoW`). `shell_open_wide()` builds NUL-terminated UTF-16 verb/path strings. No child process is created at all, so no console can appear; spaces and Chinese file names also survive unchanged. `explorer /select,` in `reveal_in_system` is a GUI program and was left alone.

### Why double click opened an edit field

`click_starts_rename(selected, selection_len, double_clicked)` gates the "click the already-selected row again to rename" rule. On the **first** click of a double click egui cannot know a second one is coming, so `double_clicked()` is false; if the row was already selected (the normal case after a previous click) the code pushed `Action::StartRename` immediately. The edit field appeared and swallowed the second click, so `Action::Open` never fired. The small chevron in front of a folder has its own `ui.interact` widget which suppresses the row's click handler — that is why only double clicking the little icon in front of a file looked normal.

**Fix.**

* New `Action::SlowClickRename(pane, path)`: the list and grid views queue the rename instead of starting it. `Action::StartRename` (F2, context menu) is still immediate.
* `App::pending_rename: Option<(usize, PathBuf, Instant)>` plus `finish_pending_rename()`, called every frame. It waits `SLOW_RENAME_DELAY = 330 ms` — just past egui's default `max_double_click_delay` of 0.3 s — and calls `ctx.request_repaint_after` so an idle, on-demand-repaint window still reaches the deadline. It only fires if that one row is *still* the sole selection and no rename is already active.
* `apply()` clears the pending rename on `Open` / `OpenNewTab` / `Navigate` / `StartRename` / `CommitRename` / `CancelRename`, so the second half of a double click always wins.
* The hover-only `name_tip` widget covering the label was removed; the full-name tooltip now hangs on the row `Response` itself. Icon area and name area therefore share one interaction path and one double-click behaviour.
* Extracted `begin_inplace_rename()` so F2, the menu and the delayed path all set up the field identically.

### Verification

6 new tests (96 total, all passing): `opening_a_file_never_starts_a_console_process` (source-level guard), `shell_open_builds_nul_terminated_utf16`, `a_pending_rename_is_cancelled_by_the_double_click`, `a_pending_rename_fires_after_the_double_click_window`, `a_pending_rename_is_dropped_when_the_selection_moves_on`, `a_slow_second_click_queues_a_rename_but_a_double_click_does_not`. Release exe rebuilt; `shots/release-sage-check.png` regenerated and reports "no red text at all". The new binary imports `ShellExecuteW`, which the old one did not. (The bare strings `cmd.exe` and `/C` remain in *both* binaries because Rust's `std::process::Command` embeds them for launching `.bat`/`.cmd` files; they are not the removed `cmd /C start` helper, and a source-level test guards against that helper coming back.)
* **Deliverables.** `dist/FilePilot-exe-win-x64.zip` and `dist/filepilot-src.zip` rebuilt from this tree.

---

## 26. A Directory Opus theme, a proper address bar, and a connected "This PC"

**What was asked.** Two screenshots compared Directory Opus with this program:
"方向键是不是很小气，颜色模板能否也加入一个Directory Opus这样的"; "它的地址栏布局和我们的布局，我们的是不是太陋了"; "左右框里面文件夹文件对齐我们也不如它"; "左侧栏此电脑…点击方向键什么都没有，跟磁盘不关联".

### What changed

* **Sixth theme `Theme::Opus`** ("Opus 经典银蓝 / Directory Opus"). `Theme::ALL` went from `[Theme; 5]` to `[Theme; 6]`; `palettes()` from `OnceLock<[Palette; 5]>` to `[Palette; 6]`. Its palette is silver chrome (`bg_window #E7EAEE`, `bg_toolbar #F1F3F6`), a **pure white** list (`#FFFFFF`), classic blue selection (`sel_active #316AC5`, `selection_bg #C9DDF3`) and `accent #1F5AA6`. `name()`/`zh_name()`/`is_opus()` added; CLI accepts `--theme opus`. `selection_radius()` returns 3 for Opus (Sage 6, others 0). Opus folder *names* are drawn in `ACCENT()` blue.
* **Address bar.** `path_bar()` row height 31 -> 36, navigation buttons 20 -> 27 px with their own plate, 1 px border and hover state; glyph 14 -> 18. `path_field()` now shows the drive icon, clickable breadcrumb segments separated by `›`, a bold current directory, and a right-hand dropdown/filter; the Opus theme gives the field a blue frame. Root paths `skip(1)` so the drive letter is not drawn twice.
* **Column alignment.** Every row now reserves a 16 px chevron column (`arrow = 16.0; arrow_w = arrow`); only directories draw/respond to the chevron, files keep the same blank slot. Name text, hover rect, rename rect and name width all start at `irect.right() + 4.0`. The modified-time column is right-aligned. This is why folders and files line up exactly as they do in Opus.
* **Sidebar drives.** `tree_view()` puts the whole tree (Quick access, This PC, Network) in one `ScrollArea`. `tree_node()` special-cases `model::is_this_pc(path)` and expands `crate::drives::drives()` into labelled drive nodes (`本地磁盘 (C:)` etc.); those drives then expand into real subdirectories. `TreeIcon::Drive` now paints `Icon::Drive`. `App::new()` seeds `tree_open` with `PathBuf::from(model::THIS_PC)` so "This PC" is expanded at start-up and the tree is visibly connected to the disks.

### Verification

`opus_is_silver_classic_blue_unlike_cool` added; the existing `selection_background_is_readable_against_accent_in_every_theme` test automatically covers the sixth palette. `shots/theme-opus.png` reports "no red text at all" and shows the drive letters and their directories under This PC, the large nav buttons and the blue folder names.

---

## 27. Built-in preview, book reading and media playback (F3)

**What was asked.** "能否集成flash、常见音视频等的内置播放、常见图书格式的内置阅读；支持预览".

### Architecture

`src/preview.rs` owns one loader: `spawn_load(path)` starts a worker thread that returns `Data { path, title, kind, note, meta, page_names, bodies, pages, cover, duration }` over an `mpsc::Receiver`. `classify()` maps extensions to eight `Kind`s (Text, Image, Book, Audio, Video, Flash, Binary, Unsupported). The F3 window in `src/app.rs` is driven by `PreviewState`, which holds the receiver, the loaded data, the current chapter, a `follow` flag, the `Audio`/`Video` players, an error string, a read-only text buffer and the image textures. Nothing blocks the UI: the window polls the receiver and both players every frame, and requests a repaint while anything is pending. Screenshot self-checks additionally wait for `rx` to finish, so they never capture the loading spinner.

`Kind` rendering:

| Kind | Content |
| --- | --- |
| Text | UTF-8 first, then `MultiByteToWideChar(CP936)` for GBK, then lossy; NUL bytes fall back to a hex dump; 400 KB cap |
| Image | `image::load_from_memory`, thumbnail to max 900 px, `ColorImage` |
| Book | EPUB (container.xml -> OPF manifest/spine -> XHTML chapters + cover), DOCX (`word/document.xml` `<w:t>` runs), CBZ (sorted zip images), PDF (`lopdf` `get_pages`/`extract_text`, first 40 pages), FB2/RTF (tag stripping) |
| Audio | `audio_tags::read_tags` + `ffprobe` metadata, a cover or first frame, 6 keyframes; Play/Stop |
| Video | tags + `ffprobe`, first frame + 6 keyframes, silent frame playback; Play frames/Stop |
| Flash | SWF header parse; explicit explanation that Flash Player was retired in 2020 and an ActionScript VM is not bundled; Ruffle detection |
| Binary | 2 MB hex dump |
| Unsupported | MOBI/AZW/CHM/DjVu/CBR/XPS/PS say so explicitly |

Chapter navigation (`◀ n / N ▶`) applies to text bodies and comic pages; media keyframes are a clickable thumbnail strip instead. "Follow selection" compares `PreviewState::path` with the single selected file of the active pane and swaps the preview when it changes; `switch_preview()` simply assigns a new state, and the old `Audio`/`Video` are stopped by their `Drop` implementations.

### The console-flash problem, again

`ffmpeg`, `ffprobe` and `where.exe` are **console-subsystem** programs. A GUI-subsystem app that spawns one with default flags makes Windows allocate a new console window for the child — the same black flash already fixed for `cmd /C start`. `preview::quiet()` applies `CREATE_NO_WINDOW` (`0x08000000`) through `std::os::windows::process::CommandExt::creation_flags` to all five call sites. `media_subprocesses_are_kept_console_free` counts `Command::new` and `quiet(&mut ...)` in the source and asserts 5/5; the needles are built at runtime so the test does not count itself.

### Playback

* **Audio.** `Audio::play()` starts a worker thread that runs `ffmpeg -ac 2 -ar 44100 -f wav` into a unique temporary WAV, then `poll()` hands it to `winmm::PlaySoundW(SND_FILENAME | SND_ASYNC)`. Doing the conversion on the UI thread would freeze the window for the length of a whole song; if the preview is closed mid-decode the worker deletes the WAV when its channel closes. `Audio::stop()` calls `PlaySoundW(null)` and removes the file.
* **Video.** `Video::start()` spawns `ffmpeg -re -an -f rawvideo -pix_fmt rgb24 -vf scale=480:270,fps=12 -`; a worker reads fixed-size frames into a `sync_channel(3)` and `poll()` uploads the newest `ColorImage` into an `egui::TextureHandle`. `Video::stop()` kills and reaps the child, drops the texture. `TextureHandle::set()` needs `&mut`, hence `self.texture.as_mut()`.
* Both players retire themselves once `duration + 1 s` has elapsed (WinMM has no completion callback and the ffmpeg pipe just ends), and stop on window close / file switch.

### SWF boundary

A SWF is not a video: it contains vector graphics, an ActionScript bytecode VM and a timeline. The preview parses the 8-byte header, the RECT stage (bit offset fixed to `8 * 8 + bit`, yielding e.g. `550 × 400`), frame rate and frame count, then states plainly that Flash Player was discontinued in 2020 and no SWF runtime is bundled. `ruffle_exe()` looks in `%LOCALAPPDATA%/Programs/Ruffle`, `%ProgramFiles%/Ruffle` and `where ruffle.exe`; when found, a Ruffle button opens the SWF with `CREATE_NO_WINDOW`.

### Verification

117 unit tests pass (up from 96; this section originally landed at 111 and the dock/scan follow-up added six more). New tests include `common_formats_are_classified`, `html_is_turned_into_readable_text`, `swf_header_is_parsed`, `media_subprocesses_are_kept_console_free`, `audio_play_is_non_blocking_and_stop_clears_state`, `a_binary_txt_falls_back_to_a_hex_dump`, `swf_rect_stage_size_is_read_from_the_real_header`, `pdf_text_is_extracted_into_a_chapter` (builds a valid PDF in memory), `previewing_a_file_opens_the_built_in_window_and_syncs_selection`, `previewing_a_directory_navigates_instead_of_opening_a_window`, `preview_chapters_switch_bodies_and_clamp_to_the_last_page`, plus the Opus theme test. Ten self-check screenshots `shots/preview-{txt,epub,docx,cbz,pdf,image,video,audio,swf,unsupported}.png` were generated from purpose-built fixtures in `shots/preview-samples/` with `FILEPILOT_TOOL_DEMO=viewer --theme opus`; text/book/SWF/unsupported shots report "no red text at all" (the red pixels in image/CBZ/video shots are the coloured test images themselves).

---

## 28. The three follow-up fixes: no dark bar, an Opus breadcrumb field, and a docked scanned-PDF preview

**What was asked.** After the first Opus/breadcrumb pass, the user supplied a larger set of Directory Opus screenshots ("这里的地址栏，要学人家的这样 … 这些尽量也学习人家的"), then: "黑色大条子，丑死了"; "这个扫描文件预览，这个左侧树双击不打开，人家的双击高中，里面的打开了"; "人家的预览"; "1 ，2、双击是打开它下方的目录列表，3 三个一起修".

### 1. The dark green/black bar under the toolbar

Pixel sampling of the supplied crop showed rows 38–47 filled almost edge-to-edge with `#24331D`, the Sage theme's text colour. It was not a pane background: it was **egui's horizontal toolbar scrollbar handle**. `ScrollStyle::floating()` draws the handle with `visuals.fg_stroke.color`, and `apply_visuals()` sets that to the theme text colour. A toolbar whose content is only slightly wider than the window produces a handle covering ~90 % of the width. `apply_visuals()` now installs a custom `style.spacing.scroll`: `foreground_color = false`, dormant handle/background opacity 0, and faint hover-only handle/background. `shots/sage-no-blackbar.png` has no full-width dark rows between the toolbar and panes.

### 2. A real Directory Opus address field

`path_field()` was rebuilt as two fixed areas: a breadcrumb strip and a 54 px right-hand control strip. Each crumb is a split control:

* The **name** is a flat button that navigates to that path and has a folder tooltip.
* The adjacent **`›` / `▾`** button toggles an `egui::popup::popup_below_widget` listing `folder_children()` for exactly that segment (sorted naturally, capped at 100). The current folder uses `▾`; ancestors use `›`, matching the reference.
* The drive/folder icon square and drive label navigate to the root; the drive `›` popup lists Desktop, This PC and every drive with its free-space detail.
* Long paths show a `…` menu containing every omitted crumb. The right strip keeps `✎` inline path editing and a current-folder dropdown.
* Back/Forward now have right-click recent-location menus backed by `Action::GoHistory(pane, slot)` and `Tab::go_to_history()`, which jumps without truncating the forward stack. Home has a right-click Desktop/Documents/Downloads/This PC menu. Tooltips were expanded to descriptive text. Details column headings gained a right-click Sort By menu.
* `shots/address-opus.png` / `shots/address-opus-zoom.png` show the segmented field with no overlap.

### 3. Tree double click and the docked preview

* `tree_node()` now distinguishes `resp.double_clicked()` / `cresp.double_clicked()` from a plain click. A double click clears equivalent open keys, re-inserts the path (so the branch stays expanded instead of toggling twice), pushes `Navigate` and `Focus`. This is the reference behaviour: double-clicking "高中" reveals its child directories below it and opens the folder in the file pane. `double_clicking_a_tree_folder_reveals_the_directories_below_it` drives a real egui double click and asserts both outcomes.
* `preview_window()` is now a resizable `egui::SidePanel::right("preview_dock")` (280–720 px, default 440 px) declared **before** `CentralPanel`, so the file panes shrink instead of being overdrawn. F3 toggles through `Action::ViewFile`; Escape, F3 on the same file and the `✕` button close it. Text edits and the scroll area fit the dock width.
* Scanned PDFs: `load_pdf()` no longer shows OCR glyph soup. `pdf_text_is_usable()` rejects six or more one-character lines; a page with no reliable text layer is decoded from its largest embedded image XObject instead. `pdf_image_to_color()` handles DCT/JPX/JBIG2 containers through the image crate and raw Flate/8-bit DeviceRGB, DeviceGray and DeviceCMYK pixels (including CMYK→RGB). If neither text nor a decodable image exists, the dock says so clearly and offers external opening. A two-page DCTDecode fixture `shots/preview-samples/pdfscan/扫描示例.pdf` demonstrates page 1 / 2 navigation.
* `shots/preview-pdfscan-dock.png` shows the right dock, 2-page metadata, the red scan page image and the `1 / 2` flipper; its header crop reports "no red text at all" (the large red rectangle is the test page itself).

### Verification

117 unit tests pass. New tests: `ocr_glyph_soup_is_not_shown_as_a_book`, `scanned_pdf_pages_are_rendered_from_embedded_images`, `double_clicking_a_tree_folder_reveals_the_directories_below_it`, `jumping_in_the_history_menu_keeps_the_forward_stack`, `f3_toggles_the_docked_preview`, `preview_is_a_resizable_right_dock_declared_before_the_central_panes`. The source-level console-free test still counts exactly five `Command::new` / `quiet()` pairs. Release build and the three screenshots above were regenerated from this tree.

---

## 29. Unpacking archives from the right-click menu, and becoming the default file manager

**What was asked.** "压缩文件右键可以解压（内置或外置解压缩软件）" and, while the work was running, "可以设置为默认资源管理器么？".

### Extraction

`src/ops.rs` grew the whole unpacking path:

* `ArchiveKind` recognises `.zip`/`.jar`, `.tar`, `.tar.gz`/`.tgz`, a single `.gz`, plus `.bz2`, `.xz`, `.7z`, `.rar` and `.iso`. `.tar.gz` is checked before the plain extension, otherwise it would look like one gzip file.
* `safe_join()` rebuilds every entry name from its `Normal` components only, so `../escape.txt`, `a/../../escape.txt` and `C:/evil.txt` are refused instead of being written outside the target folder (the classic "zip slip").
* Built-in readers: `extract_zip()` (the `zip` crate, directories and files), `extract_tar()` (the `tar` crate, with `flate2::read::GzDecoder` for `.tar.gz`; links and devices are skipped) and `extract_gz()` for a single compressed file.
* Outside helpers: `external_unpacker()` looks for 7-Zip (`Program Files\7-Zip\7z.exe`), WinRAR (`Program Files\WinRAR\WinRAR.exe`), the `tar.exe` that ships with Windows, and finally `where 7z.exe` / `where tar.exe`. `run_external()` drives them with `7z x -y -o<dir>`, `WinRAR x -y -o+` or `tar -xf <file> -C <dir>`, always through `preview::quiet()` so no console window appears.
* `start_extract()` / `start_extract_external()` run on the usual worker thread and report through the existing `JobEvent::Progress` / `JobEvent::Done` channel, so the job strip shows the progress and the stop button works.

The right-click menu of an archive gains three commands (`row_menu()` in `src/ui.rs`): **解压到当前文件夹 / Extract here**, **解压到 <名字> / Extract to <name>** (a new folder with a free name, opened when the job finishes) and **使用外部解压程序 / Extract with an external program**. A multi-selection unpacks every selected archive. `Action::ExtractArchives` resolves an empty list to the current selection, refuses to start while another job runs, and `poll_job()` opens the folder that was created.

### Default file manager

`src/defaults.rs` registers the program as the folder handler. Windows has no file-manager picker, so the shell keys under `HKEY_CURRENT_USER` are used:

| Key | Value |
| --- | --- |
| `Software\Classes\Directory\shell` | `open` (the default verb) |
| `Software\Classes\Directory\shell\open` | `MUIVerb = Directory File`, `Icon = <program>` |
| `Software\Classes\Directory\shell\open\command` | `"<program>" "%1"` |
| `Software\Classes\Directory\Background\shell\open\command` | `"<program>" "%1"` |
| `Software\Classes\Drive\shell\open\command` | `"<program>" "%1"` |
| `Software\Classes\CLSID\{20D04FE0-…}\shell\open\command` | `"<program>" "%1"` |

**The command belongs in the `command` subkey.** The first version wrote it as the *default value* of `Directory\shell\open`; Windows ignores that and found no program at all, so Explorer answered "该文件没有与之关联的应用程序执行该操作" for every folder. The key names now end in `\open\command`, and `the_command_lives_in_the_command_subkey` guards it.

**The verb needs a name of its own.** A verb without `MUIVerb` is shown in the context menu as the whole command line - the menu read `"C:\Windows\DirectoryFile.exe" "%1"`. With `MUIVerb = Directory File` and `Icon = <program>` the entry reads "Directory File" and carries the program's own picture; `restore_explorer()` deletes both again.

The stale `DelegateExecute` values are deleted, because Explorer hides behind them and Windows would keep calling Explorer. `restore_explorer()` writes `explorer.exe` and the two delegate handles (`{e2a7935d-…}` for directories, `{f81e9010-…}` for drives) back. The keys are relative to `HKEY_CURRENT_USER`, so no administrator rights are needed and other accounts are untouched - but the registration points at the program's current path, so it should be run from a fixed folder before registering. `register()` refuses to write anything when the program file itself is missing, and the confirmation toast shows the exact command that was registered.

**`DelegateExecute` has to be masked, not deleted.** The Explorer delegate also exists in `HKEY_LOCAL_MACHINE`, and the two hives are merged: deleting our copy simply lets the machine-wide one show through again, so Explorer kept handling the folders. The registration now writes an **empty** `DelegateExecute` of its own, which masks it. `the_explorer_delegate_is_masked_with_an_empty_value` guards that.

The menu entries live under 工具 / Tools and show a check mark once the program is registered. The registry itself is never touched by the tests beyond a scratch key (`Software\DirectoryFile\SelfTest`) that is deleted again, so running the test suite cannot change how the person's Explorer behaves.

### Verification

130 unit tests pass (up from 117). New tests: `archive_names_are_recognised`, `folder_names_drop_the_double_extension`, `entries_cannot_escape_the_destination`, `a_zip_is_unpacked_and_unsafe_entries_are_skipped`, `a_tar_gz_is_unpacked`, `a_folder_of_its_own_gets_a_free_name`, `extracting_from_the_menu_starts_a_job`, `the_handler_is_registered_under_the_current_user_only`, `the_command_lives_in_the_command_subkey`, `the_verb_carries_a_name_instead_of_the_raw_command`, `the_handler_command_passes_the_folder_to_the_program`, `the_current_user_branch_can_be_written`. `shots/extract-demo.png` shows the demo switch unpacking an archive and opening the result, and `shots/extract-menu-zoom.png` shows the three new menu commands. The registration itself was checked on the machine it was written for: opening a folder through the shell verb starts this program (`Directory File` window) instead of Explorer.

---

## 30. A new icon, a command line for the registration, and a machine that could open folders again

**What was asked.** After the registration was added, the person reported the Explorer error "该文件没有与之关联的应用程序执行该操作" for every folder, then complained that the context menu entry read `"C:/Windows/DirectoryFile.exe" "%1"` instead of "Directory File", and finally that the icon was ugly.

### What was actually wrong

Three separate things, found by reading the live registry and testing the shell verb:

1. **The command was in the wrong key.** It had been written as the default value of `Directory\shell\open`; Windows reads the `command` **subkey**. Fixed in `defaults.rs` (keys now end in `\open\command`), guarded by `the_command_lives_in_the_command_subkey`.
2. **`DelegateExecute` was only deleted.** Explorer keeps that value in `HKEY_LOCAL_MACHINE`, and the hives are merged, so deleting our copy let the machine-wide one show through again and Explorer stayed in charge. The registration now writes an **empty** `DelegateExecute` of its own, which masks it.
3. **The registered program no longer existed.** `C:/Windows/DirectoryFile.exe` had been removed, so the shell had a command and no program - exactly the error in the report. `register()` now refuses to write anything when the program file is missing.

The machine was put right by registering the program from a fixed place (`%USERPROFILE%\Documents\FilePilot\DirectoryFile.exe`), writing the `command` subkeys, the empty `DelegateExecute`, `MUIVerb = Directory File` and `Icon = <program>`, and then opening a folder through the shell verb: the program started with the `Directory File` window instead of Explorer.

### The icon

`tools/make_icon.py` draws the icon from scratch - a rounded blue tile with a vertical gradient, a white folder and a thin blue divider that hints at the two file panes. It writes `assets/directoryfile.png` and an `.ico` with ten sizes (16 … 256) using nothing but `zlib` and `struct`; `build.rs` embeds it with `winresource` as before. The old icon was a yellow folder on a blue monitor.

### The command line

`DirectoryFile.exe --set-default` registers the program and exits, `--restore-default` gives the folders back to Explorer. Both print what they did, so the registration can be scripted or run from a shortcut.

### Verification

131 unit tests pass. New tests: `the_command_lives_in_the_command_subkey`, `the_verb_carries_a_name_instead_of_the_raw_command`, `the_explorer_delegate_is_masked_with_an_empty_value`. The shell itself was the test: opening a folder through the system's "open" verb starts `Directory File` and not Explorer.

---

## 31. Copying more than one file, and a close button on every dialog

**What was asked.** "左右对话框中间的复制移动，每次只能一个文件复制移动" (with a screenshot of the middle column) and "每个弹窗右上角应该加上 x 关闭按钮，每次都要到底下点确认", then "好像也只有中间这里的属性右上角没有关闭 x".

### Copy and move took a single file

`Tab::selected_paths()` looked only at `tab.entries`, the folder's own items. The pane actually shows `tab.rows`, the flattened list of those entries **plus the children of every folder that was opened in place**. A selection made inside an opened folder therefore did not exist as far as the program was concerned: the list came back empty, the code fell back to "the item under the cursor", and the copy or the move handled exactly one file. The middle column's buttons were even greyed out, because their enabled state came from the same empty list.

* `selected_paths()` now walks `rows` first (the order the person sees) and then adds anything selected that the quick filter hides.
* `selection_size()` counts the same set, so the status bar agrees with the list.
* `Tab::reload()` no longer drops a selection whose file lives inside an opened folder: the old code pruned the selection to the folder's own entries, so every refresh (F5, or the refresh after a copy) emptied it. The check on disk is used for those items now.

`copying_to_the_other_pane_takes_the_whole_selection` and `copying_takes_files_inside_an_opened_folder` copy three files each - three at the top level, and three inside a folder that was opened in place - and `a_selection_inside_an_opened_folder_survives_a_refresh` keeps the selection across a reload.

### Every dialog can be closed from its title bar

The seven dialogs in `app.rs` (message, new folder, rename, delete, conflict, properties, path) were built as `egui::Window` without an `open` flag, so egui drew no close button and the only way out was the button at the bottom - which for the properties window was often out of sight. `App::dialog_window()` now builds every one of them with `.open(&mut win_open)`, which puts egui's ✕ in the top right of the title bar; clicking it sets `close` and the dialog goes away. The tool windows (batch rename, audio tags, search) already had that flag.

`shots/dialog-properties.png` shows the properties window with its ✕; `FILEPILOT_DIALOG_DEMO=1` opens that dialog for the self-check.

### Verification

134 unit tests pass (up from 131).

---

## 32. Themes that follow the system or the clock, a manual in the menu, and Enter that searches

**What was asked.** "风格能跟随系统，或者根据时间变换么？", "readme.txt 根据选择的语言自动中文英文，放在上方菜单栏的关于里" and "这个地方输入完文字，按回车就该搜索，而不是只能点开始搜索".

### Themes that decide for themselves

`Theme` grew two members, `System` and `TimeOfDay`; they have no palette of their own. `theme::palette_of()` resolves them:

* **System** reads `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme` - the flag Windows itself uses - and picks the dark or the light palette.
* **TimeOfDay** uses the local clock: dark from 19:00 until 07:00, light in between. The rule sits in `is_night_hour()` so it can be tested at its edges.

Both answers are cached for ten seconds (`auto_flags()`), so a frame neither reads the registry nor asks the clock. The window asks for a repaint every 20 seconds while an automatic theme is active, so the colour changes at 19:00 even when nobody touches the mouse. The choice is stored in the same `theme.txt` as the other themes, and `--theme system` / `--theme time` set it for a screenshot.

### The manual, in the language of the menu

`src/readme.rs` holds the text of the manual twice - Chinese and English - and `readme::text(lang)` picks one. "F1" and "帮助 / Help > 关于 Directory File" open the same window now; the About entry that used to sit at the end of the Tools menu was moved here, so it is only in one place; it shows the manual in the language chosen in the menu, and switching the language while the window is open changes the text at once. `shots/about-zh.png` and `shots/about-en.png` show both.

### Enter starts the search

In the search window the name field now starts the search when Enter is pressed - in the location field and the "containing text" field as well. The key is read while the field has the focus, so a stray Enter elsewhere does nothing.

### Verification

139 unit tests pass (up from 134). New tests: `the_automatic_themes_resolve_to_a_palette`, `the_dark_hours_run_from_seven_in_the_evening_until_seven_in_the_morning`, `the_system_setting_is_read_without_panicking`, plus the two readme tests.

---

## 33. A folder tree like Explorer's, and a desktop that finally opens the desktop

**What was asked.** "文件夹树，学习windows资源管理器，默认主目录此电脑，然后风格布局也类似，就是桌面 文档 下载 图片，其他的不列出来，不然左侧一大串文件夹" and then "现在的桌面 主目录，一点击就跑到了c:盘users下的用户目录里了，上方的成了摆设".

### The tree

The side panel now has one root, like Explorer:

```
▼ 此电脑
    桌面
    文档
    下载
    图片
    本地磁盘 (C:)
    本地磁盘 (D:)
    本地磁盘 (F:)
    网络
```

The four places everybody uses come first, the drives follow, and the network sits at the end - the same order Explorer uses. The other shell folders (3D objects, videos, music) are left out, and the separate 快速访问 list at the top of the panel is gone, because those four entries are already there. "This PC" is the node that is open at start-up.

### Why 桌面 opened the user folder

`model::known_folder()` asks the shell for the well-known folders with `SHGetKnownFolderPath`, and the GUIDs it passed were wrong: FOLDERID_Desktop was `{B4BFCC3A-1BA5-4DB2-87E5-399BA0F4DE0C}` and FOLDERID_Documents was `{FDD39AD0-238F-46AF-ADB4-6C85450348E7}`, but the code had the bytes of neither. The call failed, the fallback `home.join("Desktop")` was used, and that path did not exist, so the folder fell back to the user profile - clicking 桌面 landed in `C:/Users/<name>`. The GUIDs are correct now, FOLDERID_Pictures was added, and a second chance reads `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders`, which is where a redirected desktop is written down.

`the_known_folders_are_not_the_user_profile` checks all four folders against the user profile.

### Keeping the panel short

Opening a folder used to expand the whole chain down to it, so a folder under `C:/Users` put every folder of `C:/` into the side panel. Now a folder inside the desktop, the documents, the downloads or the pictures is shown through that entry instead, and only "This PC" has to be open. The comparison ignores case and the `\\?\` prefix that `canonicalize` adds, which is what made the first attempt miss the desktop altogether.

### Verification

141 unit tests pass (up from 139). New tests: `the_known_folders_are_not_the_user_profile`, `a_folder_in_the_desktop_is_recognised_through_the_extended_prefix`. `shots/tree-explorer-style.png` shows the new tree with the desktop highlighted.

---

## 34. The clipboard, the Recycle Bin, packing files, and what else a file manager should have

**What was asked.** "文件只有复制移动，没有粘贴，我从其他地方复制，换个地方没法粘贴了" and "还有什么要补充的，你想想".

### The Windows clipboard

The program had its own little clipboard - a list of paths in memory - so a file copied in Explorer could not be pasted here, and a file copied here could not be pasted in Explorer.

`src/clipboard.rs` talks to the shell's clipboard format instead:

* `files()` reads CF_HDROP, the "drop list" the shell keeps, with `DragQueryFileW`. That is where Explorer puts copied files, so they can be pasted here.
* `set_files()` writes the same format back, so files copied here can be pasted into Explorer or any other program. The paths go into a `DROPFILES` header followed by the double-null-terminated wide-character list.
* `is_cut()` reads "Preferred DropEffect": Explorer writes DROPEFFECT_MOVE for a cut and DROPEFFECT_COPY for a copy, so a paste knows whether to move or to copy.

Copy and cut now put the files on the Windows clipboard as well (the program's own list stays as a fallback), and paste takes the files from there. The row context menu gained a 粘贴 entry that only appears when the clipboard really holds files.

### Deleting goes to the Recycle Bin

Deleting was permanent: `remove_file` and `remove_dir_all`, no way back. `src/trash.rs` hands the files to `SHFileOperationW` with FOF_ALLOWUNDO, which is how the shell puts things in the Recycle Bin. When the shell refuses (a drive without a bin, for instance) the old permanent deletion is used, so nothing is left behind.

Shift+Delete is the way to delete for good, and the confirmation window says which of the two is going to happen.

### Packing files

Unpacking was there, packing was not. "压缩为 ZIP…" in the context menu asks for a name and writes a zip with the built-in writer - folders keep their names inside the archive, so unpacking it gives the same tree back.

### Two more small ones

* Ctrl+Shift+V pastes into the *other* pane, the way a classic two-pane file manager does it.
* "在此处打开命令行" opens a command line in the folder of the file that was clicked.

### Verification

145 unit tests pass (up from 141). New tests: `files_survive_a_round_trip_through_the_clipboard`, `pasting_brings_in_files_that_were_copied_elsewhere`, `a_zip_is_written_and_can_be_read_back`, `deleting_moves_the_file_to_the_recycle_bin`.

### Still worth doing

* Drag and drop between the panes.
* Undo for rename, move and delete (Ctrl+Z).
* Checksums, and comparing two folders.
* A file list that remembers its column widths and sort per folder.

---

## 35. A Recycle Bin in the tree, the system folders filtered out, and a window that opens maximized

**What was asked.** "左侧在网络上方加入回收站，具有删除、还原、清除功能" and "里面的这个文件夹是不是彻底过滤掉" (with a screenshot of `$RECYCLE.BIN` under a drive in the tree), plus "directoryfile 打开后默认最大化吧".

### The Recycle Bin in the tree

The tree now ends with the Recycle Bin and the network, the way a file manager does it:

```
▼ 此电脑
    桌面 · 文档 · 下载 · 图片
    本地磁盘 (C:) (D:) (F:)
    🗑 回收站
    📁 网络
```

Clicking 回收站 opens a window with what is in the bins of every drive: the name, the path the file had before it was deleted, and check boxes. Three buttons do the work:

* **还原** puts the files back where they were. If the old place is taken, a free name is used, the way the shell does it.
* **永久删除** removes the entry from the bin for good.
* **清空回收站** empties every bin of every drive.

`src/recycle.rs` reads the bins the way Windows writes them: the data sits in `$Rxxxx`, and next to it `$Ixxxx` holds the path the file had, its size and the time it was deleted - that is what a restore needs. Both versions of the information file are understood: version 1 (32 bit size and time, path in a fixed 520 characters) and version 2 (64 bit, path length in characters).

The tree entry is not a folder - the path `:recycle:` cannot exist on Windows - so it has no fold arrow and clicking it opens the window instead of navigating.

### The system folders are gone

`$RECYCLE.BIN` and `System Volume Information` were visible in the tree, because the tree listed every folder it found. They are now left out of the tree *and* of the file list (`model::is_system_folder`), even with hidden files turned on - the Recycle Bin has its own place in the tree now, and the second one is noise everywhere.

### The window opens maximized

`ViewportBuilder::with_maximized(true)` for the normal run; the screenshot mode keeps its fixed size so the pictures stay the same size.

### Verification

147 unit tests pass (up from 145). New tests: `the_information_file_is_read`, `a_version_one_information_file_is_read_too`. `shots/recycle-window.png` shows the window with the bin of this machine (3055 items), `shots/tree-with-recycle.png` the new tree.

---

## 36. The clipboard Windows 11 actually uses, and a background menu like Explorer's

**What was asked.** "从资源管理器剪切 复制，过来鼠标右键没有弹出粘贴，菜单栏粘贴提示剪贴板是空的" and "空白处鼠标右键，至少应该粘贴 新建 属性 排序方式 刷新，这些吧。剪贴板里是 'DataObject' + 'Ole Private Data'（OLE 数据对象），和 CF_HDROP 要兜底".

### What was really on the clipboard

Looking at the clipboard of the machine showed this list of formats:

```
DataObject · Preferred DropEffect · CF_BITMAP · PNG · Ole Private Data · CF_DIB · CF_LOCALE
```

**No CF_HDROP.** The shell does not always put the file list on the clipboard as CF_HDROP; Windows 11 hands out an OLE data object instead, and the file list has to be *asked for* from that object. Reading the raw clipboard alone therefore finds nothing - which is exactly what the program did: "the clipboard is empty".

`src/clipboard.rs` now reads both ways:

1. the raw format, `GetClipboardData(CF_HDROP)`, which is what most programs put there;
2. the OLE data object: `OleGetClipboard` gives the `IDataObject` the shell offers, and `GetData(CF_HDROP)` on it produces the drop list with the file names. The object is asked through its table of functions - QueryInterface, AddRef, Release, GetData - and released afterwards.

The cut flag still comes from "Preferred DropEffect" (DROPEFFECT_MOVE for a cut), which is a plain format and needs no data object. The thread is put into OLE mode once, with `OleInitialize`, before the data object is used.

`the_clipboard_carries_files_both_ways` writes two files to the clipboard and reads them back through both paths.

### The background menu

The right-click on an empty place now reads like the one in Explorer:

```
查看 >            (details, list, icons, tiles, thumbnails)
排序方式 >         (name, size, type, date)
刷新               Ctrl+R
──────────────
粘贴               Ctrl+V
粘贴到另一窗格      Ctrl+Shift+V
压缩为 ZIP…
在此处打开命令行
──────────────
全选 / 计算文件夹大小
──────────────
新建 >             (folder, text document)
属性               Alt+Enter
──────────────
上一层
```

The paste entry is always there now, like in Explorer: whether something can be pasted is decided when it is used, not by the menu. "新建 > 文本文档" makes an empty text file and puts its name into the rename field.

### Sorting, made easier to find

The sort was already there - clicking a column heading, right-clicking it, and the 查看 menu all lead to it - but the row menu had none of it, and in the tile and thumbnail views there is no heading to click at all. The right-click menu on a file now has a 排序方式 submenu as well, with a tick on the key in use, and so has the menu on an empty place.

`the_list_can_be_sorted_by_name_size_and_date` checks the order by name, the order by size, and that choosing the same key again turns the order around.

### Verification

148 unit tests pass. `shots/background-menu.png` shows the menu.

### The menu of the empty space under the files

The right-click on an empty place gave nothing as soon as the folder held
files. The reason was where the menu was attached: it hung on the rectangle
behind the rows, so it only existed where there were rows. Below the last
row there was no response at all, and a right-click there went nowhere -
right-clicking a *selected file* worked, because that menu belongs to the
file.

The list now takes only the height it needs (`max_height`), and the space
below it is a response of its own with the same menu. The tile and thumbnail
views got the same treatment.

That change put the rubber band in a corner: it worked over the clip rect
*inside* the scroll area, which had become shorter with the list - so a drag
starting in the empty space under the last row selected nothing. The rubber
band now works over the whole body of the pane, list and empty space
together, and the rows it hits are the ones of the current frame.

### Verification

148 unit tests pass.

---

## 37. Double-clicking the desktop opens this program

**What was asked.** "能否像 Directory Opus 一样，在 windows 桌面空白处双击，就唤醒 directoryfile".

The desktop is a shell namespace with the class
`{00021400-0000-0000-C000-000000000046}`. Windows opens it with the "open"
verb of that class; without one, Explorer opens a window of its own.

`src/desktop.rs` writes that verb for the current account - no administrator
rights, and it can be taken back at any time. Three places are written, so
that every Windows version finds one of them:

```
HKCU\Software\Classes\CLSID\{00021400-0000-0000-C000-000000000046}\shell\open\command
HKCU\Software\Classes\DesktopBackground\Shell\Open\command
HKCU\Software\Classes\Desktop\shell\open\command
```

Each of them gets the command

```
"<program>" --desktop
```

so the folder that opens is the desktop of whoever is logged in - wherever
it lives. The verb container also needs the default value "open", the same
way the folder classes work; without it the shell keeps handling the desktop
itself.

The switch is in the menu: 工具 > 双击桌面时打开本程序, with a tick when it is
on. The command line has `--set-desktop-handler` and `--restore-desktop-handler`
as well.

**Note.** The desktop's background is handled by the shell itself, and the
synthetic mouse events a test can send do not reach it (even Ctrl+A on the
desktop does nothing that way), so this one has to be tried by hand.

### The switch has to say what it means, and the shell has to read it again

Two things came out of trying it:

* The mark in front of a menu entry was the character "✓", and that
  character is missing from the font - it showed as an empty box. The
  marks are now drawn with two strokes (`icons::Icon::Check` and
  `icons::Icon::Cross`), so a tick and a cross show up in every font. The
  排序方式 menus use the same marks, and they no longer carry a character
  either.
* The shell reads its list of handlers when it starts. A change of the
  desktop therefore only reaches the desktop after the shell has been
  started again - which is why the switch could be turned on and off
  without anything happening. There is a menu item for it now:
  工具 > 重启资源管理器（让设置生效）, which ends the shell; Windows brings
  it back by itself.

---

## 38. An XP theme, thinner lines, and a middle column without words

**What was asked.** "xp 风格是什么样的？现在的除了暖米黄都偏冷" with a picture of Windows XP Explorer, "高对比有点丑，不要了，换 xp 风格", "这个间隔距离太宽了吧，一条线宽足够了" (the column headings), "还有这两条线，也细的" (the pane splitters) and "文字不要了，只要图标…杵在中间太宽了一条" (the middle column).

### The XP theme

The picture was the Windows XP Explorer in the Luna theme: a blue window, a cream grey frame, pale yellow folders and a deep navy selection. That is now `Theme::Xp` (中文名"XP 复古"), and it takes the place of the high contrast theme, which nobody wanted to look at.

* the frame is the cream grey of that era (#ECE9D8), the lists are white;
* the accent and the selection are Luna blue and the deep navy (#0A246A);
* the folders are pale yellow again - `icons::folder` learned a fourth set of
  colours, after the cool blue, the Matcha green and the dark blue;
* the yellow hint boxes (`info_bg`) and the warning colour are the ones of
  that time as well.

### Lines instead of bands

Three places drew a wide band where a line would do:

* the grips between the column headings painted a six pixel band of `sep`
  colour - now the heading background with a hairline down the middle;
* the splitters between the panes were four pixels of border colour - now
  the window background with a hairline in the middle of the handle;
* the middle column drew a frame of its own, so beside every splitter two
  lines stood side by side. The frame is gone; the splitter's hairline
  stays.

### The middle column says nothing

The middle column with 搜索 / 查看 / 复制 / 移动 / 批量改名 / 音频 / 新文件夹 /
属性 is now eight icons without words, and the column is 40 pixels wide
instead of 66. The name and the shortcut are still there, in the tooltip
that appears when the mouse rests on an icon.

### Verification

149 unit tests pass. `xp_is_the_classic_luna_colours` checks the colours of
the new theme. `shots/theme-xp.png` shows the whole window in it.
