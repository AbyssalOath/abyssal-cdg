# Host Mode (beta)

Abyssal CDG Creator can also **run a karaoke night**. Point it at the
folder that holds your karaoke files, and it keeps a searchable song
library, runs the singer rotation, plays the songs on a TV or projector,
plays background music between singers and prints a songbook for the
tables.

Host mode is **new and in beta**. It has been tested on large real
libraries (16,000 songs on a network drive), but not yet at many real
karaoke nights. If something goes wrong during a show, please
[report it](https://github.com/AbyssalOath/abyssal-cdg/issues).

Guests can also **request songs from their own phones**: they scan a QR
code, search your song list and get in line, while the rotation stays
yours. See [Song requests from phones](#song-requests-from-phones).

## Contents

- [Turning it on and off](#turning-it-on-and-off)
- [Your song library](#your-song-library)
- [Running a night](#running-a-night)
- [The singer screen](#the-singer-screen)
- [The audience screen](#the-audience-screen)
- [Song requests from phones](#song-requests-from-phones)
- [Background music](#background-music)
- [The songbook](#the-songbook)
- [Venues: settings for each place you host](#venues-settings-for-each-place-you-host)
- [Settings and your data](#settings-and-your-data)
- [Known limitations](#known-limitations)

## Turning it on and off

Host mode is **off until you turn it on**. Just making karaoke files? You
never need it, and nothing in it runs while it's off: no library
scanning, no folder watching, no music.

- After the first-launch disclaimer the app asks once whether you'd like
  it. **Not now** is fine; you won't be asked again.
- The **🎤 Host** button in the top bar turns it on later and switches
  between making files and hosting. Switching back to the editor never
  loses anything in Host mode.
- **⚙ Host settings** has **Turn off Host mode**, and **Turn off and
  remove Host data…**, which deletes Host mode's own saved files (see
  [Settings and your data](#settings-and-your-data)). Your song files and
  your editor projects are never touched.

## Your song library

Click **📁 Add your karaoke folder…** and pick the folder with your songs.
Add as many folders as you like (**➕ Add folder…** in ⚙ Host settings).
Subfolders are included, up to 16 levels deep.

### What it plays

- **CD+G**: a `.cdg` with an audio file of the same name next to it
  (`.mp3`, `.ogg`, `.flac`, `.wav` or `.m4a`).
- **MP3+G zips**: a `.zip` holding a `.cdg` and its audio. It plays
  straight from the zip; nothing is unpacked into your folder.
- **Karaoke videos**: `.mp4`, `.mkv`, `.webm`, `.avi`, `.mov` and `.m4v`
  (H.264, H.265/HEVC, VP9, AV1 and other common formats, decoded by the
  bundled ffmpeg).
- **Abyssal projects** (`.abyzl`), with no export needed: Host mode makes
  the same CD+G an export would, while the song loads, and plays it with
  the project's audio. It looks and sounds exactly like the exported
  file, including the silence an export adds before the lyrics (the
  project's **Intro lead-in** setting). The project's audio file has to
  still be where the project says, and every line has to be timed.
- **Timed lyrics files**: an `.lrc` or UltraStar `.txt` with an audio
  file of the same name next to it, played the same way, as a new
  project would export them (default colours, the title and artist from
  the file's tags or its name, and a lead-in when the lyrics start
  right away). A `.txt` only counts if it starts with UltraStar's
  `#TITLE:`-style header.

A project or lyrics file only becomes a song by itself when there's no
`.cdg`, zip or video with the same name: if you export next to the
project, the library plays the exported file (and **Open in the editor**
still finds the project).

Third-party `.cdg` files that scroll, or that set a transparent colour,
play correctly. Damaged packets in old rips are skipped instead of
garbling the screen.

### How songs are named

Songs are listed by **artist and title, read from the file name**: the
app doesn't open the files to scan them, which is what makes large
libraries quick. It understands the common styles:

- `Artist - Title.cdg`, and `Title - Artist` too.
- Disc IDs in front, such as `SC8125-03 - Artist - Title`. The disc ID is
  searchable and can be shown in the songbook.
- Noise such as `[Karaoke]`, `(Instrumental)`, `[MP3+G]` or a leading
  track number is dropped.

When a folder mixes orders, **Auto (guess per folder)** decides for each
folder: a side that matches the folder's name, or that repeats more often
(artists repeat, titles mostly don't), is taken as the artist. You can
choose **Artist - Title** or **Title - Artist** for a folder instead, next
to it in the folder list.

Something read wrong? Right-click the song and choose **✏ Fix artist /
title…** or **↔ Swap artist and title** (for one song, or every song in
that folder). This only changes how the song is listed: **the file isn't
renamed**. A fixed name stays fixed when the library is rescanned, and
**↺ Back to the name from the file** undoes it.

Each song gets a **song number** that never changes, so a number written
on a request slip or printed in the songbook still means the same song
next month.

### Search

Type in the search box: artist, title, disc ID or song number. Capitals,
accents (`beyonce` finds Beyoncé), `&` or "and", "feat." or "ft.", and
punctuation don't matter.

### Duplicates

A song that's in the library more than once (the same artist and title,
whatever the capitals and punctuation) shows **×2**, **×3**... after its
title, and **Duplicates** next to the search box lists only those. Hover
the mark to see which copy guests see: the songbook and the phones list
each song once, choosing a copy that plays, a video before a zip before a
CDG, then the lowest song number. Every copy stays in the library for you,
and nothing is deleted.

### Fixing a song in the editor

Hear a timing mistake during the night? Right-click the song and choose
**🎬 Open in the editor**. Host mode keeps running (the singer screen,
the music and the phone room carry on), and **🎤 Host** brings you back.

- If the song was made in Abyssal, it opens its project: an `.abyzl` with
  the same name next to the song (`Queen - One Vision.abyzl` beside
  `Queen - One Vision.cdg`), or one of the editor's **Recent** projects
  with the same artist and title. Fix it, export it over the old files,
  and the library picks the new version up by itself.
- A CDG made somewhere else opens as a new project with its audio. Paste
  or load the lyrics, click **Parse lyrics**, then **Import timing from
  this song's .cdg** to copy its timing onto them.
- An `.lrc` or UltraStar song opens with its audio and its lyrics, timing
  included.
- A video or zip with no project can't be opened (there's no timing in it
  the editor can read).

### Keeping it up to date

The library **watches your folders**: add, rename or delete a song and the
list updates by itself within a few seconds. As a backup, every folder is
also checked every 5 minutes, and **🔄 Rescan now** checks everything at
once.

The library is **remembered between launches**: it appears at once when
Host mode opens, and only folders that changed since are read again. On a
16,000-song network library that took the first visible song from 25
seconds to a fraction of a second.

### Network folders (SMB / NAS)

A folder on a network share works like any other: a NAS, a Windows share,
or a Mac's shared folder.

- **Windows:** a mapped drive (`Z:\Karaoke`) or a network path
  (`\\nas\media\Karaoke`).
- **macOS:** connect in Finder (Go → Connect to Server, `smb://nas`); the
  share appears under `/Volumes`.
- **Linux:** mount it (your file manager's "Other Locations", or a `cifs`
  entry in `/etc/fstab`).

Network folders show a 🌐 in the folder list. Over a network, change
notices from the share don't always arrive, so the regular checks are
what keep the list current. Host mode only ever **reads** your song
folders: it never writes, renames or deletes anything in them.

## Running a night

The **🎤 Host mode** screen has three parts: the library on the left,
what's playing and the controls in the middle, and the singers on the
right.

### Singers and songs

1. **➕ New singer…** and type a name, or type a new name when queuing a
   song.
2. Find a song and right-click it for **🎤 Queue for…**, or drag it onto a
   singer. For a quick add, type the singer's name and a song number (or
   search) in **Singer** and **Song**, and press Enter. Names you know
   come up as you type: click one, or press ↓ and Enter.
3. Press **▶ Start next singer**.

Each singer has their own queue. Right-click a singer or a song for more:
**⬆ Earlier / ⬇ Later** to reorder a queue, **👥 Give to…** to move a
song to someone else, **⏫ Play next** to jump one song to the front, and
**⏫ Sing next** to move a singer up to next. **☕ Away (skip for now)**
skips a singer until they're **✔ Back**, and **↩ Put back** returns a
song that was started to its singer's queue.

While a song plays: **⏸ Pause / ▶ Resume**, **⏹ Stop** (the next singer
waits until you start them), and **⏭ Next singer** (end this song and
start the next one now). A song stopped or skipped fades out over a few
seconds ([Sound and video](#sound-and-video) sets how many). **▶ Play it again** replays a song from the
"Already sung tonight" list.

### Birthdays and first-timers

Right-click a singer and choose **🎂 Birthday** or **⭐ First time**. When
they're up, their **Up next** screen gets a gold ribbon across the top
("Happy birthday, Ann!" or "Bo's first time up! Make some noise!") and
confetti falling behind it.

- A birthday shows on every one of their turns tonight. A first time shows
  only until they've sung their first song.
- The list of singers shows 🎂 or ⭐ next to their name, so you can see who
  you marked.
- In a duet, both singers' names go on the same ribbon.
- **Nothing to celebrate** takes the mark off. **🌙 New night…** clears it
  along with the rest of the night.
- It's only on the singer screen, never on phones. Nothing changes during
  the song itself.

### Duets

Right-click a queued song and choose **🎤 Sing with…** to add a second
singer, pick someone else, or make it a solo again (**✖ Nobody**). Both
names show on the singer screen (with both photos, if they have them), in
the phones' line-up and on the crowd's card. It's still the first
singer's song: it's in their queue, takes their turn and plays in their
key.

If the partner is away when the song comes up, it goes ahead with just
the singer whose song it is. With **A duet counts as a song for both
singers** ticked in ⚙ Rotation, Fair play counts it for the two of them.

Guests can also ask each other from their phones: see
[Duets from phones](#duets-from-phones).

### Keyboard shortcuts

| Key | What it does |
|---|---|
| **Space** | Pause or resume the song |
| **N** | Start the next singer. While someone is singing, press it twice (within 3 seconds), so a stray press can't cut them off |
| **←** / **→** | Back or ahead 10 seconds |
| **−** / **+** | Key down or up a semitone (**=** works as **+** too) |
| **F1** to **F8** | The sound board's first eight pads |
| **F11** (Mac: **Ctrl+Cmd+F**) / **Esc** | On the singer screen: fullscreen on or off / off |

They work on the Host screen and when the singer screen's window is the
active one. While you're typing in a box (a search, a singer's name) the
keys type as usual: click outside the box (or press Enter or Esc) first.
If you start typing a name with no box active, the shortcuts ignore it
(apart from a first letter N). Point at **⌨ Shortcuts**
at the top of the Host screen for this list.

### Key and tempo

Next to the song's progress bar:

- **Key − / +** moves the song down or up a semitone at a time, as far as
  6 either way, at the same speed.
- **Tempo − / +** plays it slower or faster, from 75% to 125%, in the
  same key.
- **↺** goes back to the original.

It works for every kind of song, CDG, zip or video, and the lyrics or
video stay in time. The song carries on while the change is worked out (a
second or two, on a typical computer: a spinner shows meanwhile), then
continues from the same point. The change is remembered for that singer
and song: the next time they sing it, tonight or after a restart, it
starts in their key.

Big changes sound less natural, as with any key changer: a couple of
semitones is usually fine, six is a stretch.

### Volume

**🔊** is the volume for all karaoke songs. While a song plays, **This
song** − / + next to it turns only that song up or down, 1 dB at a time
(3 dB is easy to hear, 10 dB sounds about twice as loud; up to 12). It's
remembered for the song, whoever sings it, tonight and on later nights,
even if you rename or move the file. **↺** goes back to normal.

Songs are already evened out for you ([volume
leveling](#sound-and-video)); this is for the odd one that still isn't
right. Hover over **This song** to see how much leveling changed it.
Turning a song far up can make it distort.

### Rotation styles

Choose one in **⚙ Rotation**. The default is the first.

| Style | Who goes next |
|---|---|
| **Round robin, newcomers up next** | Everyone takes turns in a fixed order. A new singer goes right after the current one (or after one more singer, or at the end: your choice), then rotates with the regulars. |
| **Round robin** | Everyone takes turns in a fixed order. New singers join the end. |
| **Fair play (fewest songs first)** | Whoever has sung the fewest songs tonight; ties go to whoever has waited longest. |
| **First come, first served** | Songs play in the order they were added, whoever added them. |
| **Manual** | Nothing is automatic: you pick every song with **Play next**. |

Also in ⚙ Rotation:

- **Songs per turn** (1 or 2) and **Most songs a singer can queue**.
- **Start the next singer by itself**. While people are in line, each
  song follows the last with only a short introduction (below). When someone
  is up while nothing plays (the first singer of the night, or the first
  after the line ran out and the music came on), the singer screen shows
  who's up and counts down first (5 to 300 seconds, 30 to begin with).
  It's on for a new night; a new night keeps what the last one had, and
  a night saved by 0.3.5 or earlier keeps the setting it had.
- **Between songs, show who's up for** a few seconds (0 to 120, 5 to
  begin with): when a song ends and someone's up, the singer screen
  shows their name and song, counting down, then their song starts. 0
  goes straight into the next song with no introduction.
- **Warn when a song was already sung tonight.**
- **Show about how long each singer waits** (ticked to begin with): next
  to each name in your singer list, such as "#3 · ~12 min", for when
  someone asks. Phones show guests the same times. It's worked out from
  the songs before theirs, so it's a guess, and there's none while
  nothing is playing or counting down (the next song is up to you then).
- **A duet counts as a song for both singers** (for Fair play; see
  [Duets](#duets)).

**⏭ Auto**, next to **▶ Start next singer**, turns that on and off
without opening the settings: off to hold the room for an
announcement or a break, on again when you're ready. **Wait** stops a
countdown that has started, for that singer only: the countdown comes
back by itself when someone else is next. After **⏹ Stop**, **↩ Put
back** or a song that won't play, the next singer also waits for you.

### The night is saved as you go

Singers, queues and tonight's history are saved after every change. If
the computer or the app crashes mid-show, start the app again and the
night is right where it was. **🌙 New night…** clears singers, queues and
history to start fresh; your rotation settings are kept. An open phone
room stays open with the same QR code, and phone guests who have left are
forgotten, so their names are free again.

### The night's recap

**📊 Recap**, at the top of the Host screen, adds up the night as it
goes: how many songs, singers and cheers, the crowd's favorites, who sang
the most, and every song in order. For you, it also shows the longest
wait (from asking for a song, or from that singer's last one, to singing
it; breaks don't count), and the songs guests asked for that night that
aren't in your library, with **📋 Copy** to take the list shopping. A song
stopped in its first minute doesn't count as sung.

- **💾 Save as a picture…** saves what you see on the left as a PNG to
  post. Change the heading to your night's or venue's name (it starts
  with your songbook's title, if you've changed that).
- Untick **Show singers' names** to leave them out of the picture and the
  text.
- **📋 Copy as text** copies the numbers and the list of songs.

**🌙 New night…** keeps the recap. Pick an earlier night at the top of
the window; **🗑 Delete this recap…** removes one. If you don't use New
night, a gap of 8 hours without a song starts another night in the
recap. Songs sung before 0.4.8 have no times or cheers.

Recaps stay on your computer, singers' names included, also when you
close the phone room and forget its guests.

### Singers from earlier nights

Everyone who has sung a song is remembered by name, with the songs they
sang and the key and tempo they sang them in. **👥 Known singers**, above
the singer list, shows them all: how many nights they've sung, how many
different songs, and when they were last here. The names come up when you
type one in **Singer**, or when you queue a song for a new singer. The
first time, the list is filled from the recaps you already have (those
don't say which key).

**Sing it again** queues a song they sang before, in the key and tempo they
last sang it in. The latest song comes first. You'll find it in three
places:

- In the **Song** box, while it's empty and there's a known singer in
  **Singer**: their last 8 songs are listed under it.
- Right-click a singer in the list → **🔁 Sing it again**: all their songs.
- In **👥 Known singers**, click a name. If they aren't in tonight's list
  yet, queuing a song adds them.

A song that's no longer in your library is greyed out. If you moved the
file, it's found again by its artist and title. Queue a song any other
way and it plays in its original key, unless you changed it for them
tonight.

Singers are told apart by name only, and capitals don't matter. Two people
called Ann count as one, so give one of them another name ("Ann K").

- **Forget…** forgets one singer: their songs and keys, and their photo and
  favorites if they're a regular from the phones. **Forget everyone…** does
  that for all of them. Recaps of past nights still name them: delete those
  in **📊 Recap**.
- Untick **Remember who sings, from night to night** and nobody new is
  added. Who's already listed stays until you forget them.

The list stays on your computer. A guest's phone gets only their own songs
from it, after they ask and you say it's them.

### Bringing singers in from other software, and backups

Moving from other karaoke software? **📥 Bring in singers…** in **👥 Known
singers** reads your regulars from a file:

- **OpenKJ**: in OpenKJ, open **Regular singers** and press **Export**.
  That makes a file called `KhRegularSingersExport.json`: pick it here.
  The older `.xml` export works too.
- **A spreadsheet** (CSV), for other software or a list you keep: a row
  for each song a singer sings. Name the columns in the first row
  (**Singer**, **Artist**, **Title**, and **Key** if you like, as `+2` or
  `-1`), in any order; or leave the names out and put them in that order.
  Most karaoke software, and any spreadsheet app, can save a CSV.
- **A backup** made here (below).

Before anything changes you see what the file brings: how many singers
and songs, who's already known here, and how many of the songs are in
your library. **Bring them in** adds them; **Cancel** doesn't.

Then they're like anyone who's sung here: their names come up when you
type them, and **Sing it again** offers their songs in their key, found in
your library by artist and title. Until they sing here, they're marked
"from OpenKJ" (or "from a spreadsheet"). Someone already known keeps
what's known about them, and gets the file's other songs added.

**📤 Export…** saves your singers three ways:

- **A backup**: your known singers, their songs and keys, and the recaps
  of past nights, in one file. Bring it in on another computer (or this
  one, after a reinstall) with **📥 Bring in singers…**. Bringing the same
  backup in twice doesn't add anything twice. (Regulars' photos and
  favorites from the phones aren't in it.)
- **A spreadsheet** (CSV): a row for each song each singer sang, with the
  key, tempo, how often and when last.
- **For OpenKJ**: a file OpenKJ's **Regular singers → Import** reads.

### Popular here

**🔥 Popular here**, next to the library's search box, shows only the songs
that have been sung at your place, the most sung first. Search in it, or
queue from it, as in the whole library. Click it again to go back.

The **Sung** column in the library has the numbers. Point at one to see on
how many nights, and how often tonight. A song stopped in its first minute
doesn't count, and copies of a song count together.

It's counted from tonight and the recaps of past nights, so deleting a
recap in **📊 Recap** takes that night's songs off. Forgetting a singer
doesn't: the count doesn't say who sang.

### Picking someone at random

**🎡 Pick**, at the top of the Host screen, spins a wheel of names on the
singer screen: it slows down and ticks as each name passes the pointer,
then shows who it landed on. For "who sings next?", door prizes, dares, or
a gift draw.

- **Names**: everyone in tonight's rotation, except singers marked away.
  Untick anyone to leave them off, and add people who aren't singing.
- **Numbers (gift draw)**: the numbers 1 to whatever you choose. Give
  everyone a number and spin once per person for the order: no basket
  needed.
- **Leave out who's been picked** (on at first): each spin skips everyone
  picked so far, which the singer screen lists under the wheel. **Start
  over** clears the list.
- **🎵 Pick a song for them too** (Names only, off at first): a moment after
  the name, a second spin lands on a song from your whole library, leaving
  out any that were sung tonight or are in line. Then **Add to their songs**
  puts it in their queue, or **Spin the song again** finds another if they
  can't sing it. Someone you typed in becomes a singer when you add it.
- Change **On the screen** for your own heading.
- More than 16 names don't fit on a wheel: they go on a reel that scrolls
  and stops on one instead.

Who wins is decided at random when you press **Spin**; the wheel then
lands on them, never on the line between two. The ticks play on your
speakers, in step with the wheel (and with your screen delay, if you set
one). The wheel stays on the singer screen until you press **Done** or
close the window. It works between songs only, it holds off the countdown
to the next singer while it's up, and it never changes the rotation by
itself: a song it picks only goes in if you add it.

### The sound board

**🔊 Sound board** at the top of the Host screen opens big pads that play
a sound over whatever's on: the song, the background music, or nothing.
It starts with **Applause**, **Air horn**, **Drum roll**, **Ba-dum-tss**,
**Ding** and **Fanfare**. The app makes these itself, so they're free to
use anywhere. They're all equally loud to the ear, a little under the
songs, so no pad jumps out.

- Click a pad to play it. Click it again to start it over. Several can
  play at once, and a pad lights up while it plays. **⏹ Stop all** stops
  them.
- **F1** to **F8** play the first eight pads (on a Mac, you may need to
  hold **fn**). They work like the other shortcuts: not while you're
  typing in a box.
- Each pad has its own volume (the slider under it), and **Board volume**
  sets them all. Both are under the main volume.
- **✏ Change the pads** lets you rename them, move them (◀ ▶, which also
  changes their F key), take them off (🗑), bring a built-in one back,
  and **➕ Add your own sound…**: any sound file (MP3, WAV, OGG, FLAC,
  M4A...) up to 25 MB, of which the first minute plays. A copy is kept,
  so the file can move. Up to 24 pads. Your sounds play as loud as the
  built-in ones, turned down or up (but never so far up that they
  distort). Your file itself isn't changed.
- That evenness is only where they start: the pad and board volumes
  then set them as loud as your room and mixer need.
- The pads are on your phone remote too, with **Stop the sounds** (untick
  **On the KJ's phone remote too** to take them off it).

The board is yours, the same at every venue. The music doesn't dip under
a pad.

### Tips

Have a tip page: a payment app's link, or your own page? Put its address
in **⚙ Host settings → 📱 Phones → Tips**, and:

- Its QR code goes on the singer screen, captioned **Tip the KJ** (write
  other words if you like, up to 30 letters). It takes a corner like the
  other codes, and looks like them (size, brightness, color). It's on
  the audience screen too, when that shows codes.
- Guests get a big **Tip the KJ** button on their phones, under the cheer
  buttons on the Line-up tab. It opens your page.

Untick either to leave it out. No money goes through the app: guests tip
on your page, as they would anyway. Each venue has its own tip link, so
leave it empty where the venue doesn't want tips asked for.

**💵 Tips** at the top of the Host screen is your own note of what came
in. Type an amount (`20`, `12.50` or `12,50`) and where from (tip jar, an
app...), and press **Add** or Enter. It's noted for tonight at the venue
in use, and the window shows each night's total by venue (a tip after
midnight counts to the evening before), all venues' totals, and all
together. Click a night to see its tips, or to delete one. **Money sign**
sets what's shown before amounts ($, €, £...), and **📤 Export (CSV)…**
saves them all for a spreadsheet. It stays on this computer.

### Recording performances

Turn on **⏺ Record each song** in **⚙ Host settings → ⏺ Recording**, and
each singer's song is saved as its own MP3: from when it starts to when
it ends, with any paused part left out. It's off unless you turn it on.

**What it records** is whatever the sound input you pick hears:

- **With a mixer** (most setups): the mics go into the mixer, not the
  computer, so the computer needs a feed back from it. Connect the
  mixer's record out, aux out or USB out to the computer (its line in, or
  a USB sound card), and pick that input. You get the singing and the
  music, mixed as the room hears them.
- **With no mixer**: pick the computer's own microphone. It records the
  room: the speakers and the singer.

The **Level** bar shows how loud the input is. Sing, or play a song, and
set the feed so the bar moves well but doesn't turn red (red means it
may distort). If it doesn't move at all: on a Mac, allow the microphone
when macOS asks (or in System Settings → Privacy & Security →
Microphone); on Windows, check Settings → Privacy → Microphone.

**Where they go**: a folder called "Abyssal recordings" in your Music
folder (or pick another with **Change…**), with a folder for each night
and a file for each song, named for when, who and what, like
`21-34 Ann - Africa (Toto).mp3`. **📂 Open** opens it. The app never
deletes them, not even **Turn off Host mode and remove its data**: they're
yours. A song stopped within 5 seconds isn't kept (it was started by
mistake).

**While a song is recorded**, the Host screen shows **⏺ Recording** next
to the transport buttons, and **Don't keep this one** throws that song's
recording away when it ends (**↩ Keep it** changes your mind). The singer
screen shows a small **● Recording** in a corner, so singers know; untick
**Show ● Recording on the singer screen** to hide it.

Let your singers know you're recording, and in some places you need their
OK to record them. If the input stops working (unplugged), the app says
so, keeps playing the show, and tries the input again by itself.

Each venue keeps its own recording settings, since what's plugged in
changes from place to place.

## The singer screen

**📺 Singer screen** opens a second window for the TV or projector. Drag
it onto the TV, then make it fullscreen: **⛶ Fullscreen** on your own
screen, double-click it, or press **F11** (on a Mac **Ctrl+Cmd+F**, or its green
button). **Esc** leaves fullscreen.
Moving the mouse over the singer screen shows a reminder of this at the
bottom for a couple of seconds; otherwise the mouse pointer is hidden
there.

The singer screen remembers where it was, so next time it opens on the
TV again: **⛶ Fullscreen** then opens it straight onto the TV,
fullscreen. (If that monitor isn't connected, the window manager puts it
somewhere it fits.)

It shows the lyrics while a song plays, and between songs who's up next
and the countdown, if you use one. You keep the controls on your own
screen. CD+G songs are scaled up to the screen without smudging their
pixels, so the lyrics stay crisp on a big TV.

QR codes can show in the corners, so guests can join any time: the
phone room's (**Scan to sign up**, or **2. Sign up** next to **1. Join
the Wi-Fi**), a Wi-Fi code, your own song request page (see
[Song requests from phones](#song-requests-from-phones)) and your tip
page (see [Tips](#tips)). **QR codes on
the singer screen**, in **⚙ Host settings → 📱 Phones**, sets their look:

- **Size** of each code: from 10% to 35% of the screen's height (22% to
  begin with). A code never takes more than about half the screen's
  width, and two codes on the same side never meet.
- **Brightness**: from 25% to 100%. A dimmer code is less glaring in a
  dark room; check that phones still scan it from where guests sit.
  The caption underneath, light letters on a black band, stays bright
  however dim the code is, so it reads from across the room.
- **Color** of the card: white, cream, yellow, mint, sky blue, lavender
  or pink. All are light, so the code's black squares still stand out.
- **Corner**: where the room's code goes: bottom right, bottom left, top
  right, top left, or **Moving**, which moves to the next corner every
  minute (bottom right, bottom left, top left, top right), so it doesn't
  sit on one spot of the picture all night. Each other code takes its own
  corner, the next one round: with the room's code bottom right, the
  Wi-Fi code goes bottom left and your request page's top left. With
  Moving, they all move round together.
- **Keep them on screen during songs** (ticked to begin with): over the
  song's picture too. On a `.cdg` song, a small code fits in the black
  bars beside the lyrics on a widescreen TV. Unticked, codes show only
  between songs.

### Your own picture, title and text

**⚙ Host settings → 📺 Singer screen** sets what the room sees while
nobody's up, with a preview at the top (press **During a song** there to
see that instead).

**Drag** the title, the sign-up line, the 🎵 music line or a picture on the
preview to move it, and pull a **corner** to size it (or use **Size** under
the preview). They stay on the screen, in the same place on any TV. **Reset
layout** puts the words back. QR codes stay in their corners: keep words
and pictures clear of those. The music line shows here while music from
your folders is on.


- **Background: 🖼 Choose a picture…**: your venue, your logo, a poster for the night.
  1920 x 1080 fits a TV exactly. Abyssal keeps its own copy, so you can
  move or delete the original. **Fill the screen** cuts off the edges of a
  picture with another shape; unticked, all of it shows, with black bars.
- **Pictures on top: 🖼 Add pictures…**: up to 30 more, over the background
  or plain black: logos, photos of last time, a drinks menu. See-through
  parts of a PNG stay see-through. Click a picture's small copy to pick one
  that's behind something, then **Bring to front** or **Remove** it (under
  the preview). They go behind the words and the QR codes, and stay clear
  of the scrolling line.
- **🖼 Add a slideshow…**: choose several pictures at once, and they take
  turns in one spot, fading from each to the next. Move and size it like a
  picture. Click it to set how long **Each stays up** (3 to 60 seconds),
  **Add to it…**, or take one out with **✖**. **Make it a slideshow…** does
  the same with a picture that's already there. Tall and wide pictures can
  be mixed: none is cut off. (Its pictures count towards the 30.)
- **Brightness** dims all of your pictures for a dark room. Words over a
  picture get a dark box behind them, so they always read.
- **Box behind the words**: how dark that box is, from 0% to 100% (73% to
  begin with). Words you've moved get a box of their own, only as big as
  they are. As it fades, the letters get a dark outline instead; at 0%
  only the outline is left and all of your picture shows. It also covers
  the 🎵 music line and the labels over a video. (The scrolling line keeps
  its own dark strip.)
- **Title**: shown big, "Karaoke" to begin with. Leave it empty if your
  picture says it already.
- **Say how to sign up**: "Scan the code to pick a song!" (or to ask you,
  with no phone room open).
- **Show a scrolling line along the bottom**: your own text, such as
  drink offers or next week's date. QR codes move up to make room for it.
- **Also show the pictures and the scrolling line between singers**: behind
  "Up next" and the crowd's cheers too (not ticked to begin with). The
  line can then also say **Who's coming up**.

Your pictures and the scrolling line never show during songs.

### Labels during songs

In the same tab, **Say who's singing** and **Say who's up next** (neither
ticked to begin with) put a small name in the top corners during songs.
They go in the black bars beside the words, so they never cover them, and
move below a QR code in the same corner. If big codes leave no room, the
label is left out.

A video that fills the screen has no black bars: there the labels show
for the first 8 seconds only, before most songs' words begin. The same
goes for `.cdg` songs on an old square-ish (4:3) TV.

### Who's coming up, scrolling during songs

**A scrolling line of who's coming up, along the bottom** (also under
"During songs", off to begin with) runs a line along the bottom all
through each song: "Up next: Bo • Then: Cy, Dee…", then your own text
from the scrolling line's settings, if you wrote some. It follows the
rotation as people sign up or change places. With nobody waiting it
says "You could be next!" (or, with a phone room open, to pick a song on
your phone), so the line is always there.

So that it never covers the words, the song is made a little smaller
(about 6% of the screen's height) to fit above it. The QR codes, labels
and cheers stay above it too. The preview in the settings shows how it
looks.

### If your TV cuts off the edges

Some TVs enlarge the picture a little, and its edges are lost. First look
in the TV's picture settings for **Just scan**, **Screen fit** or
**Overscan**: turning that off is the best fix. If there's nothing like
that, raise **Margin** (up to 10%) in the 📺 Singer screen tab until you
can see everything. It moves songs, words, QR codes and cheers in from
the edges; your own picture still goes all the way out.

### Sound and video

**🔈 Playback** settings (in ⚙ Host settings):

- **Sound output**: the system default, or a specific device (for example
  the TV over HDMI, or a mixer's USB input). **🔄 Look for devices again**
  after plugging one in.
- **Background music output** (the same as the songs, to begin with):
  background music from your folders can play through another output,
  for example a second sound card or the other outputs of a USB audio
  interface. Plug that into its own mixer channel and the music has a
  fader of its own, apart from the songs. Fades still work the same way.
  Spotify and other music apps play through whatever output they're set
  to themselves.
- **Stereo or mono** (stereo to begin with): stereo plays left and right
  as the song has them, for a pair of speakers. Mono gives the same sound
  from both sides, left and right mixed together. For one speaker, or a mixer channel that only
  takes one side of the computer's sound: nothing played on just one side
  of a song (some old recordings put a guitar or the backing singers
  there) is lost. Songs, music and sound effects alike; it applies at
  once, even mid-song. Also in ▶ Just play.
- **Screen delay** (0 to 500 ms, 0 to begin with): holds the lyrics back
  for speakers that play late. Bluetooth speakers often lag by 150-250 ms,
  so the lyrics run ahead of the music. Play a song you know, stand where
  the singer does, and raise it until the words change color as you hear
  them; it applies as you move it. The sound itself isn't changed. Each
  sound output keeps its own delay. **System default** counts as one
  output, so if you switch speakers in your computer's own sound
  settings, check the delay again. Speakers on a cable need none.
  **👆 Tap-along test** works the delay out for you, between songs: it
  plays a steady click through the speakers, and you tap the Space bar (or
  the button) exactly when you hear each one, 12 times. **Use** sets what
  it found; fine-tune it by ear with a song if needed. Background music
  from your folders is silent meanwhile; pause your own music app first.
- **Volume leveling** (on to begin with): plays every song about equally
  loud. The app measures how loud a song sounds as it loads it, then turns
  loud ones down and quiet ones up. Background music from your folders is matched to
  the songs the same way (Spotify or a browser isn't: use its own
  volume). Files are never changed. If songs sound too quiet next to the
  microphones, turn up the computer's channel on your mixer, not the main
  volume, which turns the microphones up too.
- **Soften the loudest moments of quiet songs** (on to begin with): some
  quiet songs have a few loud moments that would distort if the song were
  turned up. This eases down just those moments, just in time, so the song
  can be as loud as the rest. Songs that don't need it aren't changed. It
  goes up to 8 dB past what the song's peaks allow, so a rare very uneven
  one may still be a bit quieter. It also keeps a song you turn up with
  **This song** from distorting. Switch it off if a song you know sounds
  squashed; you'll hear the difference straight away.
- **Songs' tone** (off to begin with): bass, middle and treble for the
  karaoke songs, 12 dB up or down each, like the tone knobs on a mixer
  channel. Set it by ear at the venue with a song playing (less bass in an
  echoey room, a little more treble for dull speakers); it changes as you
  move it, and **Flat** puts them back. Background music, sound effects
  and the microphones aren't changed. Turned up, the loudest moments are
  rounded off gently instead of cracking. Also in ▶ Just play. Not here on
  purpose: a full equalizer, or echo and other microphone effects. That's
  the mixer's job, and a computer adds delay to a microphone.
- **How loud are your songs?**: listens through your library, silently,
  and says how many songs leveling turns down or up, how many need their
  loudest moments softened, and which stay quieter than the rest. With
  over 200 songs you can check 200 from all over the library, which is
  enough to tell, or all of them, which takes longer. It works in the
  background and waits while someone sings. **Save report…** makes a
  spreadsheet of every song measured. Nothing is changed, and nothing
  leaves your computer.
- **When you stop a song** (3 seconds to begin with, up to 10): how long
  it takes to fade out after **⏹ Stop**, **⏭ Next singer** or **↩ Put
  back**. The singer screen moves on straight away; the next song, or the
  background music, waits until the last one has faded. 0 cuts it off at
  once. A paused song is already quiet, so it just stops.
- **Video quality**: 1080p, or **720p (lighter on older computers)** if
  videos stutter.

## The audience screen

Have a second TV the room watches, besides the one the singer reads the
words from? The **audience screen** is a window for it: who's singing
and what, a big line-up of who's next with about how long until each one
is up ("in ~5 min"), the QR codes to sign up, and your own title,
picture and scrolling line.

It's **off until you turn it on**: tick **Use an audience screen** in
**⚙ Host settings → 👥 Audience screen**. With just one TV, leave it
off; nothing about it shows. Once it's on, **👥 Audience screen** in the
Host screen opens it. Drag it onto its TV and double-click it for
fullscreen (Esc leaves fullscreen), the same as the singer screen. It
opens there next time.

It has **settings of its own**, the same kinds as the singer screen's,
so the two can differ:

- **What it says**: what's being sung (on to begin with), how long until
  each one is up (on), and the songs of the people in line (off, so the
  next songs stay a surprise).
- **A title** at the top.
- **Its own background picture**, filled or whole, and its brightness
  (dimmer reads better).
- **QR codes**: the same codes as the singer screen (the phone room's,
  the Wi-Fi's and your request page's), down the right-hand side, at a
  size of their own, and during songs too if you like, whatever the
  singer screen does with them.
- **A scrolling line** with who's coming up and your own text, on here
  and off on the singer screen if you like.
- **A margin** for a TV that cuts off the edges.

Each venue keeps its own audience screen settings. The keyboard
shortcuts work in its window too.

## Song requests from phones

Guests scan a QR code, search your song list on their phone and put
themselves in line. They don't install anything, and they can be on any
network: your Wi-Fi, the venue's guest Wi-Fi or mobile data. You approve or
remove anyone, and the rotation stays yours: phones only add songs for
the guest holding them. With no internet at all, the app can serve phones
on its own Wi-Fi instead ([local-only mode](#with-no-internet-local-only-mode)).

### Setting it up (once)

Phones and the app talk through a small **relay** on the internet, so
nothing needs setting up on your router. In **⚙ Host settings → 📱
Phones**, choose one:

- **Set one up on my Cloudflare account (free).** Abyssal puts its relay
  on your own Cloudflare account for you. Make a free account at
  dash.cloudflare.com, create an API token from the **"Edit Cloudflare
  Workers"** template (My Profile > API Tokens > Create Token), paste it
  and press **Set up the relay**. It takes about a minute. You get a free
  `workers.dev` address, or you can use a domain of your own that's on the
  same Cloudflare account. The token is kept in your computer's password
  store (Keychain, Windows Credential Manager or the Secret Service), so
  Abyssal can update the relay later; it's only ever sent to Cloudflare.
  The free Workers plan is plenty for karaoke nights.
- **My own relay.** If you run the relay yourself (it's in the `relay`
  folder of Abyssal's source, with instructions), enter its address and
  press **Test connection**.
- **Abyssal's shared relay**: not online yet.
- **Only this computer's Wi-Fi (no internet).** See
  [local-only mode](#with-no-internet-local-only-mode) below.

**Wi-Fi code (optional).** Fill in your Wi-Fi's name and password, and a
second QR code appears next to the room's code (and on the singer screen
with it): "1. Join the Wi-Fi", "2. Scan to request songs". Phone cameras
join a network from a code like this in one tap.

**Songs you don't have.** With **Guests can ask for a song that isn't in
the library** ticked (it is to begin with), a guest whose search finds
nothing can send you the artist and title, with a note if they like.
Their name goes with it unless they untick **Put my name on it**. If you
already take requests on your own web page, put its address in the box
underneath (it has to start with `http://` or `https://`): phones then
open your page instead, and with **Show its QR code on the singer
screen** ticked, its code shows on the TV with the caption you choose
(**Can't find a song?** to begin with), even when no phone room is
open. Unticking **Guests can ask for a song
that isn't in the library** turns all of this off, your page's code
included.

**When you get the song.** Put its files in your songs folder: once the
folder scan picks it up, the app matches it to the request by artist
and title (case, punctuation, accents and a leading "The" don't count,
and "Rosanna (Karaoke Version)" matches a request for Rosanna). The
guest who asked gets a big **Your song is here!** on their phone, with
a **Sing it!** button that opens the song, ready to request. If their
phone isn't connected right then, they see it when they're back. It
works for requests sent without a name too: only the phone that asked
is told. In **📝 Requests** the request is ticked off and says "In the
library now as #12", and a message at the top tells you. A request
with only a title (no artist) has to match the title exactly, so a
request for "Hello" doesn't match every song called Hello.

**Guests' photos.** With **Guests can add a photo** ticked (it is to begin
with), guests can add a photo from their phone's camera or photos, on
the **Me** tab. It shows next to their name in your rotation, and big on
the singer screen with "Up next" when they're called up. The phone
crops it square and shrinks it before sending, which also leaves out
where it was taken and any other details the camera saved; the app
then checks it and saves its own small copy. The phone remembers the
photo and sends it again next time. The singer screen is public, so
you can take any photo off (see below).

### During the night

Press **📱 Phones** at the top of the Host screen and **Open the room**.
The window shows the QR code (also **📋 Copy the link**, for a group chat
or a poster). With **Show it on the singer screen** ticked, the code also
appears in a corner of the TV.

On their phone, a guest:

- types their name and is in (or waits, if you ticked **New guests wait
  for me to let them in**);
- searches your whole song list by artist, title or song number, even
  with a weak signal: the list is kept on the phone;
- or browses it like a songbook: every artist, A to Z, to scroll
  through (a strip of letters down the side jumps to one, and ↑ back to
  the top), or one letter's (sorted the same way, so "The Beatles" are
  under B), then an artist's songs. The phone's Back button goes back to
  the artists;
- can add songs they like to sing to their favorites (**Add to my
  favorites** on a song), and find them again under **My favorite
  songs** above the letters. Your app keeps them, so they're there on
  another phone too;
- can tap **Surprise me** for a random song, or, if you tick **Show
  guests what's popular tonight**, look at **Popular tonight**: the
  songs sung most tonight (and the ones waiting in line, when the
  line-up shows songs). It's off unless you turn it on;
- adds songs, reorders or removes their own, and can say they're
  taking a break. A song can carry a short note for you ("key down 2",
  "it's for Sarah's birthday"): it shows with the song in your rotation
  (📝), in **Up next**, and by the key and tempo buttons while it plays;
- gets a buzz, a beep and a big "Nearly your turn!" on their phone at
  two singers away, and "You're up next!" after that, while the page is
  open (iPhones don't let web pages vibrate, so there it's the beep and
  the alert). Guests can turn it off on their Line-up tab;
- sees the line-up: each turn coming up, with the singer's song (unless
  you untick **Show what everyone is singing, not only who**) and about
  how long until it starts, worked out from the songs' lengths (a
  `.cdg`'s from its size; others as they played, or the night's
  average);
- can ask another guest to sing a song with them (see
  [Duets from phones](#duets-from-phones));
- can cheer for whoever is singing (not themselves), with five big
  buttons on the Line-up tab: **Clap**, **Fire**, **Love**, **Haha** and
  **Party** (see [Cheers](#cheers));
- can change their name on the Me tab, a few times and then once every few
  minutes. Their place in line and their songs stay. They can't take a
  name somebody here has, and a name you gave them stays. Untick **Guests
  can change their name** in Host settings → 📱 Phones to switch it off;
- can get their songs from other nights: if someone with their name has
  sung at your place before, there's a button **I've sung here before: get
  my songs**. You're asked if it's them. After **✔ Same person**, their
  phone lists the songs they sang (up to 50), and they can ask for one **like
  last time**, in the same key and tempo;
- can look at **Popular here**, the 20 songs sung most over all your
  nights, if you tick **Show guests what's popular here, over all
  nights**. It doesn't say who sang them;
- can show you a big **Show the KJ** card with their name and next song;
- can add a photo for the screen (if you allow it).

In the **📱 Phones** window:

- **New guests wait for me to let them in** (off unless you tick it).
  - **Off**: everyone gets straight in. If the name is already taken (by
    another guest, or a singer you added by hand), their phone first asks
    what to call them: they tap one of a few ideas ("DJ Ann", "Ann from
    work") or type another name. If they really are that Ann, on a phone
    that has forgotten them (a private tab, a cleared browser), they tap
    **That's me!** They join as **Ann (new phone)**, with none of Ann's
    songs, and you're asked if it's the same person. **✔ Same person**
    makes that phone Ann's: her place in line, songs, photo and favorites,
    plus anything added meanwhile. After **✖ Someone else** their phone
    asks them for another name. Check before you say yes: anyone can tap
    the button.
  - **On**: guests wait for **✔ Let in** or **✖ Turn away**, and the
    window says when the name belongs to someone already here. If you add a
    singer with that name while the phone is still waiting, the first
    **✔ Let in** only shows the warning, and a second click links them.
    While a guest's phone is connected, nobody else can take their name:
    they're asked for another one.
    Unticking the setting lets in everyone who's waiting.
  - Either way, guests who need you also show at the top of the Host
    screen, so you don't have to open this window.
- **Guests**, with a green dot for phones connected right now. Each
  guest's **…** menu (or right-click) has **Rename…**, **Away**, **This is
  really…** (link the phone to a singer you added by hand; their songs
  merge), **Remove their photo** (it comes off the rotation and the
  singer screen, and they can't add another unless you choose **Let them
  add a photo again**) and **Remove from the room** (disconnects the
  phone for good; their singer and songs stay in the rotation, their
  photo is deleted). Point at a guest's photo to see it bigger.
- **✔ Let everyone in** appears when two or more guests are waiting.
- **Taking song requests**: untick it to pause requests (for example at
  last call). Guests can still look through songs.
- **Close the room…** disconnects every phone and the QR code stops
  working. Opening the room again makes a new code. You choose:
  - **Keep guests as regulars**: their names, photos and favorite songs
    are kept. Next time, when someone joins with a regular's name, you're
    asked if it's them, and **✔ Same person** (or **✔ Let in**, if guests
    wait for you) gives them back their photo and stars. Until you
    answer, they're in without them, as anyone can type a name.
  - **Forget guests and their photos**: tonight's guests and their
    photos are deleted. Regulars from earlier nights stay.

  **Regulars** in the window lists them, with **Forget** for one and
  **Forget all regulars**.

The **📱 Phones** button shows a light (green: phones can connect;
amber: connecting to the relay; red: something needs you, with the
reason when you point at it) and how many guests are waiting to be let
in. The room survives restarts: if the app or the computer restarts, the
same QR code keeps working and phones reconnect on their own. Requests
made while a phone was offline are sent when it's back. A phone that's
locked, or showing another app, disconnects after a while (phones do that
to web pages), and reconnects when the guest comes back to the page.

Singers you add by hand work exactly as before, and phones and
hand-added singers share one rotation.

**📝 Requests**, at the top of the Host screen, lists the songs guests
asked for that aren't in your library, newest first, with the number not
yet ticked off. Each one shows the song, the guest's note, who asked
(blank if they chose not to say) and when. Tick **Got it** once you have
the song, **🗑 Delete done** to clear the ticked ones, and **Export for a
spreadsheet…** to save the list as a `.csv` file. The list is kept
between nights, up to 1,000 requests (the oldest ticked ones go first
when it's full). A message on the Host screen says when a new request
comes in.

### Duets from phones

When a guest picks a song, **Sing with someone** lists the other guests
in the room. They tap a name, and that phone gets a big "Ann wants to
sing with you!" with the song, **Yes, let's sing!** and **No thanks**.
The button is also on each of their songs on the Line-up tab, to ask
later, ask someone else, or go back to a solo.

- **Nobody waits for an answer.** The song is in line straight away as a
  solo, and the partner is added when they say yes. Once the song starts,
  it's too late to join in. Your singer list shows who was asked.
- Both phones get the "nearly your turn" alerts. The partner sees the
  song under **Your songs** and can drop out of it there.
- **No pestering**: a guest can wait for two answers at a time, and a
  "no" is final for that song that night.
- Only guests with a phone in the room can be asked. For anyone else, use
  **🎤 Sing with…** yourself.

**Guests can ask each other to sing a song together**, in **⚙ Host
settings → 📱 Phones** under **Duets**, turns it off (ticked to begin
with). Like the cheers below, it needs an updated relay.

### Cheers

Each tap on a guest's phone floats up the edge of the singer screen and
fades. They stay in a narrow strip at each side: on a `.cdg` song on a
widescreen TV that's the black bars, so they never touch the lyrics, and
on a video it's the very edge. They keep clear of the QR codes, and only
so many show at once however fast people tap.

In **⚙ Host settings → 📱 Phones**, under **Cheers**:

- **Guests can cheer for the singer from their phones** (ticked to begin
  with).
- **Show the crowd's cheers on the singer screen after each song** (off
  to begin with): for 8 seconds, "Give it up for" the singer, with how
  many of each cheer they got. Guests can keep cheering while it's up,
  and the numbers go up as they do. It counts applause and doesn't grade
  the singing. The next singer's intro follows it. It shows when a song
  ends or you press **⏹ Stop**; **⏭ Next singer** skips it.

If you use your own Cloudflare relay, update it after updating Abyssal
(the **📱 Phones** window offers it), or phones keep the old page without
the buttons.

### Your phone as a remote

Your own phone can be a remote for the show. In the **📱 Phones** window,
press **📲 Use my phone as a remote…**: a code appears on the laptop, never
on the TV. Scan it with your phone, and the laptop asks **A phone wants to
control the show**: press **Allow**. That's it.

The remote shows who's singing and what, with big buttons: **Pause** /
**Resume**, **Stop**, **Next singer** (or **Start next singer** when
nobody's on), the volume, this song's own volume, music between singers,
the sound board's pads, and the line-up, where ↑ and ↓ move a singer. **Stop** and **Next singer**
ask first while someone is singing. Singers with no song yet are listed
last, without arrows (they're not in the rotation yet).

- The code works once, for 5 minutes. If someone else scans it first,
  you'll see the question too: say **Don't allow**, and scan the new code
  that comes up.
- One phone at a time. **Disconnect** stops that phone at once.
- It lasts the night: a new night, or closing Abyssal, ends it, and you
  scan again next time. Tick **Remember my phone** to keep it. If you
  lose that phone, press **Disconnect**.
- With your own Cloudflare relay, update it first (the window tells you).
  Wi-Fi only mode needs nothing extra.

### With no internet: local-only mode

Choose **Only this computer's Wi-Fi (no internet)** in **⚙ Host settings
→ 📱 Phones**, and the app serves the phone page itself. No relay and no
internet are involved. Guests join the same Wi-Fi as this computer and
scan the code as usual. Everything above works the same way.

- **Address phones use** is picked automatically (the network this
  computer uses, preferring a home network address and skipping virtual
  adapters such as Docker's). If the computer has several, choose one.
  If the address in use is a public internet address, the settings warn
  you: people outside your Wi-Fi could reach the page too, though they'd
  still need the room's code. **Port** is 8765 unless you change it.
- The code contains this computer's address. If you print it for the
  tables, give the computer a fixed address in your router's settings, so
  the code still works next time.
- Under the status line, the window says when **a phone has opened the
  page**. Until then it lists what to check:
  - The phone must be on the same Wi-Fi, not mobile data.
  - Some guest Wi-Fi networks keep devices apart ("client isolation"):
    use the main Wi-Fi, or a phone's hotspot for everyone.
  - The computer's firewall must let the app accept connections. Windows
    asks the first time: allow it on private networks. macOS asks too, if
    its firewall is on. On Linux, open the port: on Fedora, for example,
    `sudo firewall-cmd --add-port=8765/tcp` (add `--permanent` to keep it).
- **It's encrypted, mostly.** Since 0.5.5, guests' names, songs and
  photos are encrypted here too, so someone watching the Wi-Fi only sees
  scrambled text. What it can't stop: someone on the same Wi-Fi who
  deliberately tampers with its traffic could change the page itself
  (it's `http`, because a home network has no certificate for `https`).
  That takes skill and intent. On your own or a private Wi-Fi it's fine;
  on a big open one, prefer a relay.
- **Wi-Fi only QR codes printed before 0.5.5 stop working.** Phones that
  scan one are told it's out of date, and the **📱 Phones** window says
  so: print the new one.

**When the internet goes down mid-night.** If a relay room can't reach
its relay for 20 seconds, the **📱 Phones** window offers **📶 Switch to
local mode**. Guests on this computer's Wi-Fi scan the new code. Their
singers and songs stay. Since their names match singers already in the
show, you're asked who's who: **✔ Same people** gives everyone their place
back at once (or **✔ Let everyone in**, if guests wait for you). The
relay room is kept: when the internet is back, **🌐 Back to the relay**
makes the code on the tables work again. Guests then scan that one, and
you're asked the same again.

### Privacy and safety

- **Everything is encrypted** on the phones and in the app (AES-256-GCM)
  with a key that's only in the QR code. The relay passes along messages
  it can't read, and it stores nothing: no names, no songs, no logs of
  them. (Local-only mode is the exception; see above.)
- Guests see your song list (artist, title, song number, disc ID: never file names
  or folders), the line-up (names and, unless you turn it off, the songs
  coming up), and their own songs. With duets from phones on, they also
  see the names of everyone in the room, and a guest who is asked to
  sing sees that song.
- **Anyone with the code can join**, including someone who photographs
  it or gets sent the link. That's what **New guests wait for me to let
  them in**, **Remove from the room** and **Close the room** are for.
- **Photos stay on your computer.** A guest's photo is deleted when
  they're removed, when a new night forgets guests who have gone, and
  when you close the room, unless you keep them as regulars. Photos are
  encrypted on the way like everything else (in local-only mode,
  nothing is, photos included). A guest can only send small photos, a
  few at a time.
- Guests are limited in how fast they can ask for things (a guest can
  send three requests for songs you don't have at once, then one a
  minute), and names and requests are cleaned of invisible and control
  characters and kept short.
- The `.csv` export of song requests is made safe for spreadsheets: text
  a guest typed that a spreadsheet would treat as a formula (starting
  with `=`, `+`, `-` or `@`) is saved as plain text instead.

## Background music

Music between singers keeps the room going. Turn it on with **🎵 Music
on** on the Host screen, and choose where it comes from in **⚙ Host
settings → 🎵 Background music → Music from**.

### My music folders

Shuffled from folders of music files on this computer or a network share
(`.mp3`, `.flac`, `.ogg`, `.opus`, `.m4a`, `.aac`, `.wav`, `.aiff`). It fades out before each
karaoke song and fades back in when nobody's up. You can set:

- **Music volume**, separate from the karaoke volume. With [volume
  leveling](#sound-and-video) on, 100% is as loud as the karaoke songs at
  their normal volume, and it goes up to 150% (never so far that it
  distorts). Point at the track's name on the Host screen to see how much
  leveling changed it.
- **Fade out before a song** and **Fade in** times.
- **Wait after a song before music**, so music doesn't jump in between
  one singer and the next.

New files in the music folders are noticed by themselves (checked every
10 minutes).

### My music app (Spotify, Apple Music, a browser…)

Use the music app you already have, with its own playlists. Start your
playlist and press play: Abyssal turns the app down and **pauses** it
before each singer, then **plays it again** and fades it back up when
nobody's up. If you paused the app yourself, it stays paused.

- **Windows:** works with any app that shows in Windows' media controls
  (Spotify, browsers, Apple Music, VLC…).
- **macOS:** works with the Spotify app and Apple Music, not a browser
  tab: for Spotify, use its Mac app. The first time, macOS asks whether Abyssal may control them: choose **Allow**. (If you chose
  Don't Allow, change it in System Settings → Privacy & Security →
  Automation.)
- **Linux:** works with any player that shows in your desktop's media
  controls (Spotify, browsers, Rhythmbox, VLC, mpv with mpris…).

**Next track in your music app** skips a song you don't want. Nothing is
sent to any online service: Abyssal only talks to the app on your own
computer, through the operating system's media controls.

## The songbook

**📚 Songbook…** in the library makes a list of every song for guests to
browse:

- **💾 Save PDF…** to print: a cover page, then songs in columns with a
  heading on every page (for example "By artist · F–G"), on Letter or A4
  paper.
- **💾 Save web page…**: one file that opens in any browser and works
  offline, with a search box and A–Z jump links. Put it on a tablet at the
  bar, or share it.

Options: the songbook's title, **Songs listed** by artist, by title or
both, **Show disc IDs**, and **Add a page of request slips** (8 slips per
page, with spaces for the singer's name, song number, artist and title).
Every song shows its song number, so a guest can just write the number
down.

A 16,000-song library makes a 311-page PDF in under half a second.

## Venues: settings for each place you host

Host at more than one place? Each **venue** keeps its own settings, so
you don't have to set the sound up again every time you move. The venue
bar is at the top of **⚙ Host settings**:

- **🏠 Venue** shows the venue in use. Pick another and its settings are
  used straight away, even mid-song: the sound moves to its output and
  the singer screen changes to its look.
- **➕ New venue…** makes one with the same settings as the venue in use.
  Then change what's different there.
- **✏ Rename** and **🗑 Remove** (it asks first; the last venue can't be
  removed).

What each venue has its own of: everything in **🔈 Playback** (sound
output, background music output, volume, screen delay, stereo or mono,
bass/middle/treble), **📺 Singer screen** (pictures, title, scrolling
line, margin), **👥 Audience screen**, **🎵 Background music**, **📱 Phones** (how phones
connect, the Wi-Fi code, what guests can do, the tip link) and
**⏺ Recording** (the sound input and folder). Your 💵 Tips note is one
for all venues, each tip marked with where it came in. The same everywhere: your
karaoke folders, the songbook, tonight's singers, the singers you know
and a Cloudflare relay you set up.

Your settings from before venues became the first venue, called "My
venue". With more than one, the Host screen shows which venue is in use
next to its name.

If phones are connected when you switch to a venue that connects phones
another way (its own relay, or this computer's Wi-Fi only), they stay
connected: the new way is used the next time you open the room.

## Settings and your data

Host mode keeps a few files in the app's own data folder, next to the
editor's preferences:

| File | What's in it |
|---|---|
| `host.json` | Host settings: library folders, songbook, and each venue's sound output, music, singer and audience screens and phone options (including the Wi-Fi name and password, if you set up a Wi-Fi code). If it ever can't all be read, Host mode keeps a copy of it as `host-unreadable-<date>.json`, uses every part that still reads, and tells you. |
| `host-library.json` | Song numbers and the names you fixed by hand. |
| `host-library-cache.json` | The remembered library, for a quick start. Safe to delete: it's rebuilt. |
| `show.json` | Tonight's singers, queues and history. |
| `host-song-volumes.json` | The volumes you set for single songs. |
| `host-screen-picture-….jpg` | The background pictures you chose for the singer screen (one for each venue that has one). |
| `host-screen-pictures/` | The pictures you put on top of it. |
| `host-sounds/` | Copies of your own sound board sounds. |
| `host-tips.json` | Your note of tips (💵 Tips). |
| `host-nights/` | The recaps of past nights (one small file each): the songs, who sang them and the cheers. |
| `host-people.json` | The singers you know from earlier nights: their names, the songs they sang, and in which key. |
| `host-phones.json` | The phone room (its address and key) and its guests' names. |
| `host-photos/` | Guests' photos (one small file each), and your regulars' photos. |
| `host-regulars.json` | Your regulars: the names you kept when closing a room, their favorite songs (by song number), and when they were last there. |
| `host-requests.json` | Songs guests asked for that aren't in your library (**📝 Requests**). |

**Turn off and remove Host data…** deletes all of these, closes the phone
room and deletes a Cloudflare token from the password store. Nothing is
ever written into your song or music folders. Host mode has no account
and no tracking. Until you open a phone room, nothing leaves your
computer (except the daily look for a new version, if you said yes to it). With one open, only the encrypted messages above go to the
relay you chose. In local-only mode, nothing goes to the internet: the
app answers phones on your Wi-Fi itself.

## Known limitations

- Host mode is a beta: please keep the files you need for a paid show
  backed up, and [report anything odd](https://github.com/AbyssalOath/abyssal-cdg/issues).
- **Proven at a small party, not yet at a busy night.** A full night
  with about 4 guests went smoothly: a laptop with the singer screen on a
  TV over HDMI, a PA over Bluetooth, wireless mics, and guests scanning
  the room's QR code to join, request songs and get in line through a
  free Cloudflare relay. It hasn't yet had a full room or a paid show.
  Try a run-through on your own setup before the first night, and keep a
  pen and paper handy the first time.
- **Phone requests over the internet need your own relay.** The app sets
  one up on your own (free) Cloudflare account, or you can run one
  yourself. There's no shared relay to use instead yet.
- **Local-only mode's page isn't `https`**: the messages are encrypted,
  but someone on the same Wi-Fi who tampers with its traffic could change
  the page. Fine for a home or private Wi-Fi; see
  [With no internet](#with-no-internet-local-only-mode).
- **One phone room at a time**, with up to 150 phones in it.
- **On macOS, a deleted folder can stay listed for a few minutes.** macOS
  sometimes reports the deletion of a recently added folder in a way the
  live update misses; the automatic check (every 5 minutes) removes it,
  or press **🔄 Rescan now**.
- **The singer screen opens where it was last, not fullscreen.** Use
  **⛶ Fullscreen** (or double-click it) at the start of a night. On some
  window managers it may not keep its position at all; drag it onto the
  TV again if so.
- Videos are decoded in software. A very old computer may need **720p**
  for 4K videos.
- **Key and tempo changes take a moment** (a second or two on a typical
  computer, longer on a slow one) and big changes sound less natural, as
  with any key changer.
- **Chinese characters have their mainland Chinese shapes.** Some look a
  little different in Japan, Korea or Taiwan; they're still readable there.
- **Duplicates are matched by artist and title only.** Two different
  tracks with the same name (a live version, another maker's track) count
  as copies, and guests see only one of them. Tick **Duplicates** to
  check, and rename one of the files if both should be listed.
- **Projects and lyrics files play as their CD+G export**, not their
  video export: no background picture, and the CD+G's own limits apply
  (in the project's own `.cdg` font: the classic pixel font, for Latin
  letters only, or the smooth font chosen in its Export settings). Every line has to be timed and the audio file has to be
  where the project says.
- **A video or zip can't be opened in the editor** unless there's an
  Abyssal project for it: there's no timing in it to import.
- **Pausing your music app on macOS** works with the Spotify app and
  Apple Music only, not browser tabs (Windows and Linux work with any app in the system's media
  controls).
