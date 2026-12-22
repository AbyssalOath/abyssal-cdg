# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project follows [Semantic Versioning](https://semver.org/) once it reaches 1.0.

## [0.5.7] - 2026-12-21

### Added
- **Sound settings for a venue with a mixer** (⚙ Host settings → Playback):
  - **Background music on its own output**, for example a second sound
    card or the other outputs of a USB audio interface, so it can have
    its own fader on the mixer.
  - **Stereo or mono**: mono gives the same sound from both sides, for one
    speaker or one mixer channel; stereo, as before, stays the default.
    Applies at once, to songs, music and effects.
  - **Bass, middle and treble** for the songs only, off to begin with.
  Mono and the tone work in ▶ Just play too.
- **Who's coming up, scrolling during songs** (Singer screen → During
  songs): a line along the bottom all through the song, with your own
  text after it. The song is made a little smaller so it never covers the
  words.
- **Audience screen** (off until you turn it on, in ⚙ Host settings →
  👥 Audience screen): a second window for a TV the room watches, with
  who's singing and what, who's next and about how long until they're
  up, the codes to sign up, and its own title, picture and scrolling
  line. Its settings are its own, so it can differ from the singer
  screen.
- **Tips** (⚙ Host settings → 📱 Phones → Tips): your own tip page as a
  "Tip the KJ" QR code on the singer screen and a big button on guests'
  phones, set for each venue. **💵 Tips** on the Host screen is your own
  note of what came in, with totals by night and venue. No money goes
  through the app.
- **Bring in singers from other software** (👥 Known singers → 📥 Bring
  in singers…): OpenKJ's regular singers (its export, JSON or the older
  XML) or a spreadsheet (CSV), with their songs and keys, so "sing it
  again" works for them from the first night. You see what a file brings
  before anything changes.
- **Export and back up your singers** (👥 Known singers → 📤 Export…): a
  backup of your singers and past nights to bring back on another
  computer, a spreadsheet, or a file for OpenKJ.
- **Recording performances** (⚙ Host settings → ⏺ Recording, off unless
  you turn it on): each singer's song saved as its own MP3, from your
  mixer's feed or the computer's microphone, a folder for each night. A
  level meter to set it up, "● Recording" on the singer screen so singers
  know, and "Don't keep this one".
- **Sound board** (🔊 at the top of the Host screen): pads that play over
  the song or the music, with a volume each and one for the board.
  Applause, an air horn, a drum roll, "ba-dum-tss", a ding and a
  fanfare, all made by the app, and your own sounds, all equally loud
  to start with. F1 to F8 play the first eight, and the pads are on the
  phone remote too.
- **Venues** (top of ⚙ Host settings): each place you host keeps its own
  Playback, Singer screen, Audience screen, Background music, Phones and
  Recording settings (sound output, volume, screen delay, pictures, Wi-Fi
  code, tip link...). Switch and
  they're used straight away. Your settings so far become the first
  venue.

### Fixed
- A Host settings file that can't all be read no longer means starting
  over: every part that still reads is used, a copy of the file is kept,
  and the app says so. (Before, all of Host mode's settings went back to
  how they start, and the file was saved over.)

If you use your own Cloudflare relay, press **Update the relay** in the
📱 Phones window: phones get the tip button, and your phone remote the
sound board.

## [0.5.6] - 2026-12-21

### Added
- **▶ Just play**: a simple karaoke player, with no Host mode and no
  setup. Press **▶ Just play** at the top, then drag karaoke songs onto
  the window: MP3+G zips, a `.cdg` with its `.mp3` beside it, videos, or a
  whole folder (or press **➕ Add songs…**). They play one after another,
  with a wait between them if you like, on a **📺 Karaoke screen** you can
  put on the TV, full screen. Pause, stop, skip, go back, jump around the
  song, the volume, and the key and tempo. Double-click a song to play it,
  drag to change the order, Delete takes one out. The list is kept for next
  time, and can be saved and opened as an `.m3u` playlist (other players'
  too). A karaoke zip or video dropped on the editor plays here too.
- **Double-click a karaoke file to play it.** Just play asks first. Yes:
  `.cdg` files open in Abyssal, and zips and videos get **Open with →
  Abyssal** (your usual zip and video apps stay as they are). **🖱
  Double-click → Stop that** takes it back. With Abyssal already open, the
  song plays in that window instead of a second copy. On a Mac, Abyssal is
  in the Finder's **Open With**; Get Info → Change All makes it open `.cdg`
  files.
- **🔎 Find the lyrics online…**, under the lyrics box: looks the song up
  by artist and title on LRCLIB, a free lyrics database, often with each
  line's start time. The match closest in length to your audio comes first,
  with a preview; use the words with their times, or the words only. It
  goes online only when you press Search, and sends only the artist and
  title.
- **📝 Write out the words from the singing…**, under the lyrics box, for
  songs with no lyrics anywhere: takes the music out, then OpenAI's Whisper
  speech model writes out what's sung, as lines each starting where the
  voice comes in. A rough draft to fix (on our test songs it got about 3 in
  4 words right in clear pop singing, fewer in loud rock), then Auto-align
  words as usual. Runs on your computer; the model (about 870 MB) downloads
  the first time.
- **📂 Whole folder**, at the top: turns a folder of songs into karaoke
  files, hands-off. For each song the music is taken out, the lyrics found
  (a `.lrc` or `.txt` beside the song, else LRCLIB, else written out from
  the singing, if you allow those), every word timed, a project saved, and
  the song exported with your Export choices and the open project's look.
  Lyrics without times are timed from the singing, and LRCLIB's times are
  moved to fit your recording if its singing starts earlier or later. At
  the end there's a list (also `Songs to check.txt`): ready, to check and
  why (which lines first), or didn't work. **Open** puts a song in the
  editor to fix. Songs that already have a `.cdg` are left alone. Close the
  window and keep working; **Stop** stops after the song it's on.
- **The real melody in UltraStar files.** An UltraStar export now writes
  each note at the pitch it's sung, heard in the song's vocals, so singing
  games can score it: words sung over several notes get several, and
  spoken or shouted lines are freestyle. "With the melody" is ticked by
  default; it takes the music out of the song first, which is slow
  (shared with any other export that needs it, and the 📂 Whole folder
  batch reuses the vocals it already has). Untick it for the old
  placeholder pitch.
- **Chinese, Japanese and Korean lyrics in the songs you make.** The
  `.cdg`, the video and the preview draw them, with the font Abyssal
  already comes with, whatever lyric font you chose. In the `.cdg`, a line
  the classic pixel font can't draw is drawn in the smooth font instead of
  leaving gaps (that helps Russian and Greek lines too). Chinese and
  Japanese are written without spaces, so each character is timed on its
  own, as if you'd marked syllables: the wipe goes character by
  character, Auto-align times each one, and LRC, UltraStar and `.ass`
  exports have a time per character. Korean is timed by word, as it's
  written with spaces. In the `.cdg` they're always two rows tall, the
  next line's preview and the artist on the title card included, and a
  long line wraps between two characters when it has no spaces.

### Changed
- The README now says what the app is for (making, playing and hosting
  karaoke) and what your computer needs, with how long the AI parts take
  on 8, 4 and 2 processor cores.

### Fixed
- At the default window size, the lyrics box's buttons were hidden under
  the panels below it. The lyrics column now scrolls.
- In the `.cdg`'s classic font and a video font missing them, Korean
  syllables were drawn as their first letter only (사 as ㅅ), and Japanese
  が, べ and the like lost their voicing marks. Plain stand-ins are now
  only used for accented Latin, Greek and Cyrillic letters.

## [0.5.5] - 2026-12-21

### Added
- **Your phone as a remote.** Pause and resume, stop, next singer (or
  start the next one), the volume, this song's own volume, music between
  singers on or off, and the line-up with singers moved up or down. Big
  buttons; stopping or skipping a song asks first, so a tap in your pocket
  can't end anyone's song. In **📱 Phones**, **📲 Use my phone as a
  remote…** shows a code on the laptop only. Scan it with your own phone,
  and the laptop asks whether to allow it. It works once, for 5 minutes; the remote gets a key of its
  own, not the guests' one. One phone at a time, with **Disconnect**. It
  lasts the night, unless you tick **Remember my phone**. With your own
  Cloudflare relay, update it first.

### Security
- Wi-Fi only mode (phones with no internet) is now encrypted too: guests'
  names, songs and photos can't be read by someone watching the Wi-Fi.
  Wi-Fi only QR codes printed before this version stop working: phones
  that scan one are told it's out of date, and the **📱 Phones** window
  tells you to print the new one. The page still isn't `https`, so
  someone who tampers with the Wi-Fi's traffic could change it; see
  HOST_MODE.md.

## [0.5.4] - 2026-12-21

### Added
- Abyssal can tell you when a new version is out. It asks once whether you
  want that, and it's off unless you say yes. When it's on, it asks GitHub
  about once a day which version is the latest, and sends nothing about you
  or your songs. You get a line at the top with **Download**, **What's
  new**, **Later** and **Skip this version**; nothing is downloaded or
  installed by itself. It never shows during a karaoke night. **⬆ Updates**
  (also under Host settings → 🎤 Host mode) switches it on or off and has
  **Check now**.

### Fixed
- Chinese, Japanese and Korean show properly instead of as empty boxes: in
  the song library, singers' names, the singer screen, the recap and its
  picture, song requests, and the editor's own boxes and lists. The PDF
  songbook prints them too, instead of question marks. Abyssal now comes
  with a font for them, which makes the download about 11 MB bigger.
  The songs you make are a different matter: `.cdg` files still can't show
  these languages, and `.mp4` videos only show them if you choose a lyric
  font from your computer that has them. Better support is planned.
- The preview's title card is in the lyric font you chose, as it always was
  in the exported video.

## [0.5.3] - 2026-12-21

### Added
- Host mode: singers are remembered from night to night. As you type a name
  in **Singer**, the ones you know come up under it: click one, or press ↓
  and Enter. **👥 Known singers** lists everyone who has sung, how many
  nights they've been here and when they were last here. It starts with
  the singers in the recaps you already have.
- Host mode: **sing it again**. The songs someone sang before are one
  click away, in the key and tempo they last sang them in: under the
  **Song** box when you've picked a known singer, in **🔁 Sing it again**
  when you right-click a singer, and in **👥 Known singers**. Keys are
  remembered from this version on; older recaps don't have them.
- Host mode: **🔥 Popular here**, above the library, shows the songs that
  have been sung at your place, the most sung first, over tonight and all
  your past nights. The library list also has a **Sung** column.
- You can forget one singer or everyone, or switch remembering off, in the
  same window. The list stays on your computer, and **Turn off and remove
  Host data…** deletes it.
- Phones: guests can change their own name, on the **Me** tab. The line-up
  and the screen follow, and their place and songs stay. A name somebody
  here already has is refused, and a name you gave someone stays. You can
  switch it off (Host settings → 📱 Phones → **Guests can change their name**).
- Phones: a guest who sang at your place on another night can tap **I've
  sung here before: get my songs**. You're asked if it's them. If you say
  yes, their phone lists the songs they sang, and can ask for them in the
  key and tempo of last time.
- Phones: **Popular here**, the 20 songs sung most over all your nights, on
  the Songs tab. Off unless you tick it (**Show guests what's popular here,
  over all nights**).

### Changed
- Phones: nobody is called "Ann 2" any more. If a guest's name is taken,
  their phone asks what to call them before they're in, with a few ideas
  to tap ("DJ Ann", "Ann from work"). If it's the same Ann on a phone that
  forgot them, they tap **That's me!** and you're asked, as before.

If you use your own Cloudflare relay, press **Update the relay** in the
📱 Phones window once to give your guests the new page. Until you do, the old
page keeps working, and a taken name still gets a number.

## [0.5.2] - 2026-12-21

### Added
- Host mode: put up to 30 of your own pictures on the singer screen
  (Host settings → 📺 Singer screen → **Add pictures…**). Drag them on the
  preview to move them and pull a corner to size them. Logos with
  see-through parts stay see-through.
- Host mode: slideshows on the singer screen. **Add a slideshow…** puts
  several pictures in one spot, where they take turns, fading from each to
  the next. You choose how long each stays up.
- Host mode: move and size the words on the singer screen the same way: the
  title, the sign-up line and the music line. Words you've moved get a dark
  box of their own, so the middle is free for your pictures. **Reset
  layout** puts them back.
- Host mode: quiet songs now get as loud as the rest even when they have a
  few loud moments, which are eased down as they play so they don't
  distort. You can switch it off (Host settings → 🔈 Playback → **Soften
  the loudest moments of quiet songs**). Songs that don't need it sound
  exactly as before.
- Host mode: **How loud are your songs?** (Host settings → 🔈 Playback)
  listens through your library and shows what volume leveling does to it,
  and which songs stay quieter than the rest. You can save it as a
  spreadsheet.

### Changed
- **📋 Copy timing to…** can copy just the fine-tuning. **Copy
  fine-tuning** puts the words' timing on a repeat whose lines are already
  tapped, and **Copy to every line with these words** does it for the whole
  song in one click, skipping lines you've already fine-tuned. No line's
  start or end time changes. Until now it always replaced the lines' times
  too, or refused if they then ran into the next line. That's still there,
  for a repeat that isn't tapped yet.

### Fixed
- Host mode: turning a song up with **This song**, or the main volume past
  100%, no longer makes its loudest moments distort.
- Copying timing onto a repeat kept only the line's start and end if one of
  the two had syllable marks (`beau|ti|ful`) and the other didn't. The
  marks are now copied along with the timing.

## [0.5.1] - 2026-12-20

### Added
- Host mode: 🎡 Pick can pick a song too. Tick **Pick a song for them too**,
  and after the name a second spin lands on a song from your whole library
  that hasn't been sung tonight and isn't in line. Add it to their songs
  with one click, or spin the song again.
- Host mode: **Box behind the words** (Host settings → 📺 Singer screen)
  sets how dark the box behind words over your picture is. At 0% it's
  gone, and the letters get a dark outline instead.

### Changed
- Host mode: volume leveling turns songs down less (to -14 LUFS, the level
  streaming services use, instead of -18). Songs came out so much quieter
  than their files that microphones on the same mixer sounded too loud. If
  you turned your speakers up for 0.4.9 or 0.5.0, turn them back down a
  little.
- Host mode: background music from your folders is now matched to the
  karaoke songs, so a quiet file no longer disappears next to them. The
  music volume goes up to 150%; 100% is as loud as the songs. **If yours is
  set high to make up for quiet files, check it before your next night.**
- Host mode: with **New guests wait for me to let them in** unticked, nobody
  waits any more. Until now, someone whose name was already in use (often a
  guest whose private tab had forgotten them), and regulars with a photo or
  favorites, still had to be let in. Now a taken name gets a number, and
  you're asked "Ann 2 joined. Same person as Ann?" **✔ Same person** gives
  them Ann's place in line, songs, photo and favorites. Nobody can take
  over someone's songs by typing their name. Unticking the setting also
  lets in anyone already waiting.
- Host mode: guests who are waiting, or who may be someone already here,
  now show at the top of the Host screen, not only in the 📱 Phones window.
- Phones: a guest waiting to be let in sees "You're not in yet. Go tell the
  KJ to let you in!" in big letters.

### Fixed
- Host mode: double-clicking the singer screen, or pressing F11 or Esc on
  it, did nothing while no song was playing, until something else woke the
  app up.
- Host mode on a Mac: the singer screen's fullscreen key is now
  **Ctrl+Cmd+F** (macOS keeps F11 for itself), a slower double-click counts
  too, and after using the window's green button, Esc, double-clicking and
  the Fullscreen button work.
- Host mode on a Mac: "My music app" now says that it needs the Spotify app
  or Apple Music, not a browser tab, and tells you if macOS isn't letting
  Abyssal control them.
- Host mode: background music from your folders could stop after a track
  (until you moved the mouse) while the singer screen was closed.
- Host mode, guests' phones: after a phone was locked or the browser was
  minimized, the page could keep showing **Connected** on a connection that
  had died. Cheers and the line-up then stayed missing or out of date until
  the guest closed the browser and opened it again. The page now gets a new
  connection when it comes back, and checks it regularly while open. While
  it reconnects, the cheer buttons stay in place, greyed out. If you use
  your own Cloudflare relay, press **Update the relay** in the 📱 Phones
  window to give your guests the new page.

## [0.5.0] - 2026-12-18

### Added
- Host mode: birthdays and first-timers. Right-click a singer and choose
  **🎂 Birthday** or **⭐ First time**. Their **Up next** screen then gets a
  gold ribbon ("Happy birthday, Ann!" or "Bo's first time up! Make some
  noise!") and falling confetti. A birthday shows on every turn that night
  and a first time only before their first song. The list of singers shows
  who's marked.
- Host mode: **🎡 Pick** someone at random. A wheel of names spins on the
  singer screen and ticks to a stop, for "who sings next?", door prizes,
  dares or a gift draw (numbers 1 to N). It leaves out singers who are away
  and, unless you untick it, anyone already picked, so spinning again goes
  on down the list. More than 16 names go on a scrolling reel instead. The
  ticks are made by the app and follow the wheel exactly. Between songs
  only; it never changes the rotation.
- Export: **Cancel export**, next to the progress bar. It stops the export
  part-way, including in the middle of a video or of vocal removal, and in
  a batch export. Files it already finished are kept and listed; the one it
  was working on is deleted.
- Colors: a warning when the lyrics would be hard to read over a background
  video, saying when in the song (for example "Male sung text may be hard
  to read over the background video at 0:12-0:20"). It also shows in the
  export checklist. The app samples the video about once a second in the
  background, looks only at the part of the picture behind the lyrics, and
  takes the Dim setting into account. With **Text outline** on, it doesn't
  warn, as the outline keeps the words readable.

### Fixed
- Video export: a background video shorter than the song no longer goes
  black for a second each time it repeats. If the clip fades in from
  black, the song still opens with that fade-in, but each repeat now starts
  just after it.

### Changed
- Video export: ffmpeg's messages are read as they come instead of at the
  end, and it no longer prints a progress line nobody sees. With an older,
  single-threaded ffmpeg, a long export could otherwise have stopped
  part-way. The app's own ffmpeg wasn't affected.
- Host mode: **Popular tonight** on the phones is now off by default. At a
  house party most songs are sung once, so the list mostly repeated what
  was just on the screen. Turn it on in ⚙ Host settings → 📱 Phones →
  **Show guests what's popular tonight**. If you've used Host mode before,
  your saved setting stays as it was.

## [0.4.9] - 2026-12-16

### Added

- **Make the singer screen your own** while nobody's up (⚙ Host settings
  → 📺 Singer screen): your venue's picture or logo behind it, your own
  title in place of "Karaoke", and a line of your text scrolling along the
  bottom ("Happy hour till 9!"). The tab shows how it looks as you change
  it. Tick a box to have the picture and the line between singers too,
  with who's coming up. Until you set any of it, the screen looks as
  before.
- **Who's singing and who's next, during songs** (same tab, off to begin
  with): small labels in the black bars beside the words, never over
  them. On a video that fills the screen they show for the first 8
  seconds only.
- **How long each singer waits**, next to their name in your singer list,
  so you can tell someone who asks. The same times as on the phones, and
  it works with no phone room open. Turn it off in ⚙ Rotation.
- **A margin for TVs that cut off the edges** (same tab): moves songs,
  words, QR codes and cheers in from the edges, up to 10%.
- **Every song about equally loud**: loud songs are turned down and quiet
  ones up, as far as they go without distorting, so you aren't reaching
  for the volume between an old CD+G and a new video. Your files aren't
  changed. On to begin with. **Most songs play quieter than before, so
  you may need to turn your speakers up once.** Turn it off in ⚙ Host
  settings → 🔈 Playback.
- **A volume for each song**: **This song** − / +, next to the main volume
  while it plays, turns that one song up or down. It's remembered for the
  song, whoever sings it, on later nights too.

### Changed

- **Stopping a song fades it out** instead of cutting it off: **⏹ Stop**,
  **⏭ Next singer** and **↩ Put back**, over 3 seconds. The next song, or
  the background music, starts after the fade. Change the length in
  ⚙ Host settings → 🔈 Playback; 0 cuts off at once, as before.
- The player's controls go onto a second line in a narrow window, instead
  of running off its edge.

## [0.4.8] - 2026-12-16

### Added

- **The night's recap** in Host mode (**📊 Recap** at the top): songs,
  singers, cheers, the crowd's favorites, who sang the most, the longest
  wait, and the songs guests asked for that you don't have, ready to
  copy. **Save as a picture…** makes one to post, with or without
  singers' names. Past nights are kept when you start a new one.
- **Duets**: two singers on one song. Right-click a queued song and
  choose **🎤 Sing with…** to add, change or remove a partner, with or
  without phones. Both names (and photos) show on the singer screen, the
  line-up and the crowd's card.
- **Guests can ask each other to sing together**: **Sing with someone**
  on a song lists the guests in the room, and the other phone asks Yes or
  No. The song is in line straight away as a solo, and the partner joins
  it if they say yes, so nobody waits for an answer. Both phones get the
  "nearly your turn" alerts. A partner on a break is left out and the
  song goes ahead. On to begin with; turn it off in ⚙ Host settings →
  📱 Phones. Relays need updating for phones to get the button.
- **Cheers from guests' phones**: while someone sings, the phones'
  Line-up tab has five big buttons (Clap, Fire, Love, Haha, Party). Each
  tap floats up the edge of the singer screen, beside the lyrics and
  clear of the QR codes. On to begin with; turn it off in ⚙ Host settings
  → 📱 Phones. Relays need updating for phones to get the buttons.
- **The crowd's card** (off to begin with, same place): for 8 seconds
  after a song, the singer's name and how many of each cheer they got,
  still counting while people clap.
- **Screen delay for Bluetooth speakers** in Host mode (⚙ Host settings →
  🔈 Playback): Bluetooth speakers play a little late, so the lyrics ran
  ahead of the music. Hold the singer screen back by up to 500 ms to
  match, for CD+G songs and videos. It applies as you move it, and each
  sound output keeps its own. Off (0) to begin with. **👆 Tap-along test**
  works it out for you: tap along to a click and it measures how late the
  speakers are.
- **Keyboard shortcuts for running the show** in Host mode: **Space**
  pauses and resumes, **N** starts the next singer (twice during a song,
  so a stray press can't cut anyone off), **←** / **→** jump 10 seconds,
  and **−** / **+** change the key. They work on the Host screen and the
  singer screen, and not while you're typing. The list is under
  **⌨ Shortcuts** at the top.

## [0.4.7] - 2026-12-13

### Fixed

- **Jumping to a spot in the song in the editor started the audio over
  from the beginning** (clicking the timeline or progress bar, the arrow
  keys, ⏪/⏩), while the time and markers showed the new spot. Broken
  since 0.3.5, on every system: the decoder added then (to stop `.m4a`
  files crashing the app) told the skip-ahead it had run out of audio
  after about a fortieth of a second. Host mode wasn't affected.

## [0.4.6] - 2026-12-11

### Added

- **"Your song is here!"**: when a guest asks for a song that isn't in
  the library and you add it (drop the files in your songs folder and
  the scan picks them up), their phone shows a big alert with the song
  and a **Sing it!** button that opens it, ready to request. It's
  matched by artist and title (case, punctuation, accents and a leading
  "The" don't matter; "Rosanna (Karaoke Version)" counts). A guest who
  wasn't connected sees it when they're back, and it shows once. In
  📝 Requests the request is ticked off with "In the library now as
  #N", and a message tells you the guest was told. Anonymous requests
  work too: only the guest's own phone is told.

### Fixed

- **The singer screen no longer freezes when the main window is behind
  another window** (a browser over Abyssal on the laptop, with the
  singer screen on the TV). Some desktops (Wayland especially) stop
  drawing a covered window, and the singer screen was drawn as part of
  the main window, so it froze with it. It now draws itself, on its own
  schedule, with the video and karaoke timed from the song's clock.

## [0.4.5] - 2026-12-11

### Added

- **More by the same artist** after **Sing this**: the answer's first
  button is **More by ABBA** (when they have more than one song), which
  opens that artist's songs, or keeps you where you were if you're
  already there. **Pick another song** still goes back to the start.

### Changed

- **The answer after Sing this closes by itself without moving you**:
  you stay where you were in the songs (an artist's songs, a search),
  instead of going back to the top. A small "Closes by itself in 8…"
  counts down under the buttons. Tapping outside it, or **See the
  line-up**, keeps your place too.
- **Messages show at the top** while a song or answer is open, so they
  don't cover its buttons.

## [0.4.4] - 2026-12-11

Four new things for guests' phones: a buzz when it's nearly their turn,
Surprise me, Popular tonight, and a note for the KJ on a song.

### Added

- **"Nearly your turn!"**: with the phone page open, a guest's phone
  buzzes, beeps and shows a big alert when they're two singers away, and
  again ("You're up next! Head to the stage now.") when they're next.
  Once each per song on stage, never while they're on a break or singing.
  iPhones don't let web pages vibrate, so there it's the beep and the
  alert. Guests can turn it off on their Line-up tab.
- **Surprise me** on the phones' Songs tab: a random song (a bit more
  often a popular one or a favorite), with **Another one** to roll again.
- **Popular tonight** on the phones: the songs sung most tonight, then
  the most recent. Songs waiting in line count too, only when the
  line-up shows what everyone is singing. Untick **Show guests what's
  popular tonight** in ⚙ Host settings → 📱 Phones to hide it.
- **A note for the KJ** on a song request (**+ Add a note for the KJ**
  on the song, up to 80 characters): "key down 2", "it's for Sarah's
  birthday". You see it with the song in the rotation (📝), in **Up
  next**, and by the key and tempo buttons while it plays. The guest
  sees it under the song in their list.

## [0.4.3] - 2026-12-11

Simpler phones for a loud room late in the night: one tap back to the
song list, nothing hidden under the tab bar, and three tabs instead of
four things to find.

### Changed

- **Phones have three tabs: Songs, Line-up and Me.** A guest's own songs
  (to move up, down or take off) and **I'm taking a break** are now on
  the **Line-up** tab, above everyone in line. Their name and photo are
  on **Me**. The **My songs** tab is gone.
- **Bigger tab bar, with icons**, and the tab you're on is marked with a
  bar along its top.
- **Bigger text and buttons** on the phones: song titles, artists, the
  letter buttons, the ↑ ↓ × buttons and **Sing this**. A song's **Cancel**
  now says **Back to the songs**.

### Added

- **After Sing this**, a big answer: the song, then "It's in your list.
  Listen for your name!" (or why not), with **Pick another song** and
  **See the line-up**. Pick another song goes back to the full song
  list, at the top.
- **Tapping Songs while on it goes back to the start**: the search is
  cleared and the full artist list shows, at the top.
- **A ✕ in the search box** clears it, on every phone.
- **‹ All artists stays on screen** while scrolling an artist's songs.
- **"Oops, not that one: take it off"** on that answer, for a wrong tap.
- **The answer goes back to the song list by itself** after 8 seconds
  (counted down on **Pick another song**), so a phone put down on the
  table is ready for the next song. It stays put when the song wasn't
  taken, so the reason can be read.

### Fixed

- **The end of a long page was hidden under the tab bar** on phones:
  the **Request it on the KJ's page** button below a long search, and
  the last singer in a long line-up.

## [0.4.2] - 2026-12-11

Guests coming back are recognised again, the phones' artist list stays
put while you scroll, and the QR codes get plainer captions and a color.

### Changed

- **Plainer QR captions** on the singer screen: **Scan to sign up** (or
  **2. Sign up** next to the Wi-Fi code) for the phone room, and
  **Can't find a song?** for your own request page. If you kept the old
  **Request a song**, it changes too; a caption you typed stays.
- **QR captions read better**: bigger, light letters on a black band,
  and they stay bright when you dim the codes.

### Added

- **A color for the QR cards** in ⚙ Host settings → 📱 Phones: white,
  cream, yellow, mint, sky blue, lavender or pink.
- **Guests back on a phone that forgot them** (Host mode): typing their
  own name again no longer says it's taken and makes them pick another
  (which left two of them, with the same photo). They wait to be let
  in, and letting them in gives that phone their place, songs, photo
  and favorites. While their old phone is connected, the name is still
  taken.

### Fixed

- **Phones forgot their guest a day and a half after first joining**,
  so a room kept open across nights (the QR codes on the tables) asked
  people for their name again. A phone now remembers for as long as it
  keeps coming back. Requests still waiting to send from an earlier
  night are dropped.
- **Scrolling every artist on a phone jumped back to the top** whenever
  the line-up changed (often, while songs play). The list now stays
  put.

## [0.4.1] - 2026-12-11

Phones keep working while the app is minimized or behind other windows.

### Fixed

- **Phones work while the app is minimized or behind other windows**
  (Host mode): guests couldn't join, add songs or send photos until the
  app was brought back to the front (unless the singer screen was open
  and showing), and songs didn't move on by themselves. The night now
  keeps running when the window isn't drawn.

## [0.4.0] - 2026-12-11

The singer screen introduces each singer again between songs, and phones
get a letter strip to jump through every artist.

### Changed

- **Each singer is introduced again between songs** (Host mode): when a
  song ends and someone's up, the singer screen shows their name and
  song with a short countdown (5 seconds to begin with) before it
  starts. 0.3.9 went straight into the next song, so nobody knew whose
  turn it was. **Between songs, show who's up for** in ⚙ Rotation sets
  it (0 to 120 seconds; 0 goes straight on, as in 0.3.9). It replaces
  0.3.9's **Between songs, when someone's up: wait**, and a night saved
  by 0.3.9 gets the 5 seconds.

### Added

- **A letter strip down the side of every artist** on phones: tap a
  letter, or slide a finger along the strip, to jump there; **↑** at the
  top goes back to the top of the list.

## [0.3.9] - 2026-12-11

No break between singers while people are in line, a Line-up that shows
every turn with its song and wait, QR codes that stay up during songs,
and browsing every artist on phones.

### Changed

- **No break between singers** (Host mode): with auto-advance on, when a
  song ends and someone is up, their song starts straight away. The
  countdown (30 seconds to begin with) is now only for the first singer
  of the night, or the first after the line ran out, while the music
  plays. **Between songs, when someone's up: wait** in ⚙ Rotation adds a
  pause if you want one (0 to begin with).
- **The phones' Line-up shows every turn**: each singer once for each
  song they have in line, with the song and about how long until it
  starts. **Show what everyone is singing, not only who** in ⚙ Host
  settings → 📱 Phones turns the songs off (names and times only).
- **QR codes stay on screen during songs**, so guests can join while
  someone sings. Make them smaller, dimmer or move them so they don't
  cover the lyrics, or untick **Keep them on screen during songs** to
  show them only between songs.
- **Browsing on phones starts with every artist**, A to Z under their
  letters, to scroll through. **All** and the letters switch between
  everyone and one letter.
- **Starred songs are now "My favorite songs"** on phones (**Add to my
  favorites** on a song).

## [0.3.8] - 2026-12-11

QR codes on the singer screen spread out, one to a corner.

### Changed

- **QR codes each get their own corner** on the singer screen, instead
  of sitting side by side: the room's code goes in the corner you choose,
  and the Wi-Fi and request-page codes take the next corners round
  (bottom right, bottom left, top left, top right). With **Moving**, they
  all move one corner round every minute.

## [0.3.7] - 2026-12-11

Clearer CD+G lyrics in a real font if you want them, and more for
guests' phones: browsing the songbook by artist, starred songs, a photo
for the screen, and regulars kept between nights.

### Added

- **A smooth font for `.cdg` lyrics.** Export… → CD+Graphics → **Text**
  now offers **Smooth: DejaVu Sans Bold** next to the **Classic pixel
  font** (still the default; existing projects export exactly as before).
  The line being sung is drawn in a real font, as big as its rows allow:
  bigger and clearer on a TV, and a long line shrinks a little to fit
  instead of dropping to small text, wrapping only when it would get too
  small. Accented letters stay full size, and Greek and Cyrillic draw.
  The next-line preview, backing vocals, artist and singer legend keep
  the pixel font, which reads better that small, unless they have letters
  it can't draw. Saved per project; the preview's **.cdg (exact)** mode
  and Host mode play it too.
- **Guests can browse the songbook on their phone** (Host mode): with the
  search box empty, the Songs tab shows letters A-Z; pick one for its
  artists, then an artist for their songs. Artists are sorted like the
  songbook ("The Beatles" under B), and the phone's Back button goes
  back to the artists. Search works as before. If your phones use a relay
  on your Cloudflare account, press **Update the relay** in the 📱 Phones
  window after updating Abyssal so they get the new page.
- **Guests' photos** (Host mode): guests can add a photo from their phone
  under **My songs**. It shows next to their name in your rotation, and
  big on the singer screen with "Up next" when they're called up. The
  phone crops and shrinks it first, which leaves out where it was taken;
  the app checks it and keeps its own small copy, on your computer only.
  Take any photo off from the guest's **…** menu in 📱 Phones, or turn
  photos off with **Guests can add a photo** in Host settings > Phones.
- **Starred songs** (Host mode): guests can star the songs they like to
  sing (**Star this song** on a song) and find them under **My starred
  songs** on the Songs tab. The app keeps them, so they follow the guest
  to another phone.
- **Regulars** (Host mode): **Close the room…** now asks whether to
  **Keep guests as regulars** or **Forget guests and their photos**.
  When a regular joins again, 📱 Phones shows it's a regular's name, and
  letting them in gives them back their photo and starred songs.
  **Regulars** in the window lists them, to forget any of them.

### Fixed

- **The close-room and rename dialogs in 📱 Phones could open behind
  the window**, hiding their buttons.

- **The singer legend on the `.cdg` title card lost letters** in songs
  with three or more voices ("Default ale male" for "Default Male
  Female"): the colors were worked out for two spaces between names,
  which the layout turned into one.

## [0.3.6] - 2026-12-11

Changes from the first real test of Host mode: the night runs itself
more, the QR codes on the TV can be made smaller and dimmer, guests can
ask for songs you don't have, and CD+G lyrics no longer run together.

### Added

- **⏭ Auto** on the Host screen, next to **▶ Start next singer**: turns
  the countdown to the next singer on and off in one click, to hold the
  room for an announcement or a break.
- **Song requests for songs you don't have.** When a guest's search
  finds nothing, the phone offers **Ask for a song**: artist, title and
  an optional note, with their name on it unless they untick **Put my
  name on it**. Requests are listed in the new **📝 Requests** window on
  the Host screen, kept between nights, with **Got it** ticks, **Delete
  done** and **Export for a spreadsheet…** (`.csv`). Turn it off in
  **⚙ Host settings → 📱 Phones → Songs you don't have**.
- **Your own song request page.** Hosts who already take requests on a
  web page can enter its address there: phones open that page instead,
  and its QR code, with a caption you choose, can show on the singer
  screen, even with no phone room open.
- **QR code size, brightness and corner** for the singer screen: the
  code's size from 10% to 35% of the screen's height, brightness 25% to 100%, any corner,
  or **Moving** to the next corner every minute.
- The **📱 Phones** window says when your Cloudflare relay is older than
  the app, with a button to update it.

### Changed

- **The next singer starts by themselves after 30 seconds** on a new
  night, including when someone queues a song while nothing is playing.
  **Wait** holds that singer until you start them; after **⏹ Stop**,
  **↩ Put back** or a song that won't play, the next singer also waits.
  A night saved by 0.3.5 keeps the setting it had.
- **⛶ Fullscreen is always on the Host screen**, and opens the singer
  screen fullscreen if it's closed. The singer screen remembers where it
  was (so it opens on the TV again), and moving the mouse over it shows
  "Double-click or F11 for fullscreen" for a couple of seconds. The mouse
  pointer stays hidden there otherwise.
- **QR codes on the singer screen are a little smaller to begin with**
  (22% of the screen's height, down from 26%), and each card's caption
  shrinks to fit.
- **CD+G lyrics are crisp on a big screen.** The singer screen scales a
  CD+G picture up in whole steps before smoothing the last bit, instead
  of stretching it unevenly.
- **"Turn off and remove Host data"** also deletes the song requests
  list (`host-requests.json`).

### Fixed

- **Letters in CD+G lyrics no longer touch.** Each letter now leaves a
  blank pixel column before the next, in Host mode and in exported
  `.cdg` files (which are therefore not byte-for-byte the same as
  0.3.5's), so words are readable instead of running together. Wide
  letters (M, W) are narrowed to fit. A clearer CD+G font is planned.

### Security

- Song requests are checked like the rest of the phone messages: guests
  must be in the room, invisible and control characters are removed,
  artist and title are cut to 100 characters and the note to 200, and a
  guest can send three at once, then one a minute. The list keeps at
  most 1,000.
- The request page address must be an `http://` or `https://` address
  with no spaces or HTML characters, and phones open it in a new tab
  that can't reach the phone page.
- The `.csv` export saves text that a spreadsheet would treat as a
  formula (starting with `=`, `+`, `-`, `@`, a tab or a carriage return)
  as plain text.

### Dependencies

- Added `chrono` (dates in the song requests list, in your local time).

## [0.3.5] - 2026-12-10

Introduces **Host mode (beta)**: run a karaoke night from the same app
that makes the files, with song requests from guests' phones. It's off
until you turn it on, and making karaoke files works exactly as before.
Also fixes a crash on `.m4a` audio files. The full guide is in
[HOST_MODE.md](HOST_MODE.md) and the app's Codex.

### Added

- **Host mode (beta)**, turned on from the new **🎤 Host** button (the app
  asks once, after the first-launch disclaimer; "Not now" is fine).
  - **Song library**: add the folders that hold your karaoke files -
    `.cdg` + audio, MP3+G `.zip`s and karaoke videos (`.mp4`, `.mkv`,
    `.webm` and more). Abyssal projects (`.abyzl`) and timed lyrics
    (`.lrc` or UltraStar `.txt` + audio) play too, with no export step:
    exactly as their exported CD+G would, lead-in included. Artist, title and disc ID are read from file names
    (both "Artist - Title" and "Title - Artist", guessed per folder), with
    right-click fixes that never rename your files. Every song gets a
    number that doesn't change. Search by artist, title, disc ID or
    number.
  - **Always up to date**: folders are watched for changes, checked every
    few minutes as a backup, and remembered between launches, so even a
    16,000-song library shows at once. Network shares and NAS folders
    (SMB) work and are marked 🌐. Host mode only ever reads your folders.
  - **Singer rotation**: five styles (round robin with newcomers up next -
    the default - plain round robin, fair play, first come first served,
    manual), each singer's own queue, away/back, songs per turn, a queue
    limit, repeat warnings, and an optional automatic start after a
    countdown. The night is saved after every change, so a crash loses
    nothing.
  - **Singer screen**: a second window for the TV or projector, with
    fullscreen, "Up next" and the countdown. Choose the sound output
    device and 1080p or 720p video.
  - **Background music between singers**, from your own music folders
    (shuffled, with its own volume and fades), or from the music app you
    already use: Abyssal fades it down and pauses it for each singer, then
    plays it again (Spotify, browsers and other players on Windows and
    Linux; Spotify and Apple Music on macOS).
  - **Songbook**: a printable PDF (Letter or A4, by artist and/or title,
    optional disc IDs and a page of request slips), or a single web page
    with search for a tablet at the bar.
  - **Key and tempo**: move the song playing up or down by as much as 6
    semitones without changing its speed, or play it at 75-125% speed
    without changing its key, for any song (CDG, zip or video). The song
    keeps playing while the change is worked out (a second or two, on a
    typical computer), then carries on from the same point. Remembered
    for each singer and song.
  - **Duplicates**: songs that are in the library more than once (same
    artist and title, ignoring case and punctuation) are marked ×2, ×3...,
    with a filter to list only them. Guests see each song once, in the
    songbook and on phones (a copy that plays, a video before a zip
    before a CDG).
  - **Open in the editor**: right-click a song to open its project in the
    editor and fix it (a `.abyzl` with the same name next to the song, or
    a recent project with the same artist and title). For a CDG with no
    project, it starts one with the song's audio, and "Import timing from
    this song's .cdg" copies the timing onto the lyrics. An `.lrc` or
    UltraStar song opens with its lyrics and timing. Host mode keeps
    running meanwhile, and so does starting a new project.
- **Song requests from phones** (Host mode). Guests scan a QR code, search
  your song list on their phone and put themselves in line: nothing to
  install, on any network (venue Wi-Fi, guest Wi-Fi or mobile data). The
  rotation stays yours.
  - On the phone: search by artist, title or song number (the list is kept
    on the phone, so search works on a weak signal); add, reorder and
    remove your own songs; take a break; see the line-up and your place;
    a big "Show the KJ" card. Requests made offline are sent when the
    phone reconnects.
  - For the host, a new **📱 Phones** window: open and close the room, the
    QR code (also shown on the singer screen between songs, if you like)
    and a link to copy. Let new guests in or turn them away (optional),
    rename, mark away, link a phone to a singer you added by hand, or
    remove a guest. Pause requests at last call. The room survives
    restarts, so the code on the tables keeps working.
  - A phone is never linked to someone else's songs without the host
    seeing it: if a guest waiting to be let in has the same name as a
    singer added in the meantime, **✔ Let in** warns first and links them
    only on a second click. And if the show's file is lost or restored
    from its backup, new singers never reuse an ID a saved phone still
    points to.
  - **End-to-end encrypted** (AES-256-GCM, with the key only in the QR
    code): the relay that passes messages along can't read them and
    stores nothing.
  - **Relay setup** in Host settings > 📱 Phones: one click puts the relay
    on your own free Cloudflare account (from an API token, kept in the
    system's password store, with an optional custom domain), or use a
    relay you run yourself, with **Test connection**. The relay's code is
    in `relay/`, with its own README.
  - **Local-only mode**, for parties with no internet: the app serves the
    phone page itself to phones on the same Wi-Fi, with no relay at all
    (unencrypted, because browsers only allow encryption on `https`
    pages; the guide explains). If a relay room loses the internet
    mid-night, the Phones window offers to switch to local mode, and
    later back to the relay room, whose code then works again.
  - An optional **Wi-Fi code** next to the room's code, on screen and in
    the window, so guests join your Wi-Fi with one scan.
- **Third-party CD+G discs play correctly**: the CD+G decoder now handles
  scrolling (smooth title cards and lyrics that roll in), the
  transparent colour, the border, and damaged packets in old rips.

### Security

Hardening from a security review of Host mode before its first release
(the review found no vulnerabilities):

- **ffmpeg only reads library files from disk.** Host mode now tells
  ffmpeg it may open local files and nothing else, whenever it decodes a
  song's audio or video. A playlist file among downloaded karaoke files,
  or named as a project's audio, can't make it fetch anything from the
  internet. ffmpeg's own default already blocked this for the bundled
  build; this no longer depends on the build.
- **Local-only mode only answers requests addressed to it.** Every
  request must name the app's own address and port, so a website a guest
  has open can't reach the room by pointing its own name at the computer
  (DNS rebinding). The phone connection must also come from that exact
  address.
- **Room codes are compared in constant time** by the local-only server,
  so response timing says nothing about a guess.
- **Local-only mode prefers a home network address.** Picking the address
  automatically now chooses a private one over a public internet
  address, and the Phones settings warn if the address in use is public
  (people outside the Wi-Fi could reach the page, though they'd still
  need the room's code).

### Changed

- **Release builds include Host mode** (the `host` Cargo feature is now
  on by default; `--no-default-features` builds the editor alone).
- **macOS**: the app can ask permission to control Spotify and Apple
  Music (only used by Host mode's "My music app" option).
- DISCLAIMER.md covers playing karaoke files in public and the patent
  status of H.264/HEVC video decoding. THIRD_PARTY_LICENSES.md now lists
  dav1d and SVT-AV1, which were already part of the bundled ffmpeg, and
  the new dependencies `notify`, `notify-debouncer-full`, `inotify`,
  `tungstenite`, `aes-gcm`, `keyring`, `qrcodegen` and `if-addrs`.

### Fixed

- **`.m4a` audio files no longer crash the app.** Playing, seeking, the
  waveform, auto-align and vocal removal all crashed on `.m4a` files,
  because the audio library this app uses (rodio 0.19) couldn't open MP4
  containers and crashed instead of reporting an error. Audio files are now
  read through symphonia directly. Other formats are unaffected: mp3, wav,
  flac and aac decode sample-for-sample the same as before.
- **Symbols that showed as empty boxes now draw.** The Undo/Redo arrows,
  the Fine-tune step's marker, the ← / → arrows in the shortcuts list and
  seek hint, and the coloured voice dots used symbols the app's fonts don't
  have. They now use ones it does, and the test that checks every UI symbol
  now asks the UI's own fonts (it used to accept a symbol only the monospace
  font had, which buttons and labels can't use).

## [0.3.4] - 2026-12-07

Security update. No changes to the app's features.

### Security

- Updated `serde_json` to 1.0.157 to fix a crash that a specially crafted
  JSON file (such as a project file) could cause by overflowing the stack
  ([RUSTSEC-2026-0650](https://rustsec.org/advisories/RUSTSEC-2026-0650)).

### Changed

- Updated `rustix`, `async-executor`, `clipboard-win` and
  `pin-project-lite` to move off unsound or yanked versions.

## [0.3.3] - 2026-12-06

The in-app Learn the Code guide (and `docs/LEARN_THE_CODE.md`) is now a
way to learn Rust from a real app, for beginners as well as experienced
programmers. No changes to the app's features.

### Changed

- **Learn the Code is beginner-friendly.**
  - A "Where to start" path for people new to programming or to Rust.
  - 47 programming and Rust terms in the Glossary, each with a real
    example from this code and a link to the official Rust book.
  - A new "Start Here: Your First Rust File" chapter that reads
    `recent.rs` line by line, then has you break it on purpose to see
    how the compiler and tests catch mistakes.
  - A separate reading order for beginners, starting with the small
    files.
  - Five step-by-step practice exercises with worked answers.
  - Plainer wording in the chapters beginners read first.
- **Every source file now has its own chapter**, including the
  pre-export checklist, the MP3+G zip writer, the exact `.cdg` preview
  and Import timing from .cdg.
- Out-of-date details in the guide corrected (file sizes, function
  names, how to open the Codex).

## [0.3.2] - 2026-12-06

Vocal removal can now leave the real voice in where it belongs: spoken
parts, samples and backing vocals the singer won't perform.

### Added

- **Keep original vocals.** Mark parts of a song whose vocals should stay
  in when vocals are removed - a spoken outro, a sample or spoken drop in
  a rap track - and the instrumental export, the video's "Remove vocals"
  and the MP3+G zip keep the real voice there while removing the singing
  everywhere else. Inside a marked part the audio is the original
  recording exactly, with a short fade at each edge. The "Vocals audio"
  export and the lyrics on screen are unchanged. See FEATURES.md.
  - **Per lyric line:** a **Keep vocals** checkbox in the timing table,
    and **Keep original vocals: On / Off** for the selected lines. A teal
    strip on the line's timeline bubble shows what's kept.
  - **Any stretch of the song:** press **K** while the song plays where
    it starts and again where it ends, or drag across the timeline's new
    **Kept vocals** row. Sections can be moved, trimmed (snapping to vocal
    onsets) and deleted on the timeline, or edited exactly in the
    **Kept-vocals sections** list. They're saved with the project and
    move with whole-song shifts and the intro lead-in.

### Changed

- Dragging a number field (such as a kept section's time) is now one undo
  step, not one per frame.

## [0.3.1] - 2026-11-28

Songs whose lyrics start right away now get their title card and "get
ready" countdown: exports can add a few seconds of silence to the start.

### Added

- **Intro lead-in.** Songs whose lyrics start right away now get time for
  the title card and the "get ready" countdown: on export, silence is
  added to the start of the song (5 seconds by default, adjustable from
  1 to 30) and every exported time moves with it, so the audio, `.cdg`,
  video, zip, stems and lyric files all stay in sync. **Auto** only adds
  it when the first line starts before 5 seconds; **Off** leaves the
  audio exactly as it is. Your audio file, the project's timing and the
  live preview don't change. New projects default to Auto; projects
  saved before this open with it Off. Under the song title/artist
  fields. See FEATURES.md.

### Fixed

- **No "get ready" countdown before a first line less than 10 seconds
  in.** The intro countdown only started after the 5-second title card
  was gone, so a song with a 5-9 second intro got no countdown. It's now
  measured from the start of the song and can run while the title card
  is up, in the `.cdg`, the video and the live preview.
- **The first line could be drawn late after an intro countdown in the
  `.cdg`.** The stream moved to the line's start before drawing it, rather
  than drawing it just ahead of time as every other line is.

## [0.3.0] - 2026-11-19

Give every custom singer their own color: songs with several named
singers no longer show them all in the Default color.

### Fixed

- **Custom singers can now each have their own color.** Typing a custom
  singer name on a line still set to Default left the line on Default,
  so every custom singer showed in the same color. A newly named line now
  moves to a free voice color slot (Male, Female, Duet, then Screaming).
  If that name is already in use, the line takes that singer's slot.
  The Colors panel has a new **Custom singers** list for changing which
  slot each singer uses, applied to all of that singer's lines at once.
  The color pickers now show which custom singers use each pair, and a
  warning appears when two custom singers share colors.

## [0.2.9] - 2026-11-19

Redo a karaoke track you already have without re-timing it: the new
Import timing from .cdg copies an existing `.cdg`'s line and word timing
onto your lyrics. Also fixes the timeline's Snap icon.

### Added

- **Import timing from .cdg (beta).** Copies the line and word timing from
  an existing karaoke `.cdg` onto your lyrics, so a track you already have
  (e.g. a censored release) can be redone - uncensored, or as a video -
  without re-timing it. A `.cdg` has no text, so the words come from your
  pasted lyrics; lines are matched by word count, tolerating different
  line breaks and added/removed lines, and a reworded line with a
  different word count keeps its start/end. Under "Load lyrics file…", or
  drop a `.cdg` onto the window. See FEATURES.md.

### Fixed

- **The timeline's Snap toggle showed an empty box instead of its icon.**
  Its 🧲 magnet is newer than the bundled emoji font (the same problem
  v0.2.7 fixed for three other icons); it's now 🎯. A new test checks that
  every symbol the UI shows has a glyph in the bundled fonts, so this
  can't slip through again.

## [0.2.8] - 2026-11-18

A bug-fix release for the MP3+G zip export, with refreshed screenshots.

### Fixed

- **MP3+G zip failed with "Encoder not found"** when the source song had
  embedded cover art (common in FLAC/M4A files). ffmpeg tried to carry the
  cover picture into the `.mp3` as a PNG, an encoder the bundled ffmpeg
  doesn't include. The conversion now copies only the audio, so the zip is
  written normally.

### Changed

- Updated README screenshots.

## [0.2.7] - 2026-11-18

A `.cdg` layout release: show a whole 3- or 4-line page at once, the
classic professional karaoke look, and long lines now wrap onto the next
row instead of getting cut off. Also fixes every icon showing as an empty
box in v0.2.6 (most visible in the Linux AppImage).

### Added

- **`.cdg` page layouts**: besides the classic current line + next-line
  preview, the `.cdg` can now show a **3- or 4-line page** - the classic
  professional karaoke look. Each line is replaced by an upcoming one as
  soon as it's sung, so the next few lines are always on screen; a
  countdown break starts a fresh page. Pick it under CD+Graphics in the
  Export dialog (saved with the project); the preview's .cdg (exact) mode
  shows it. Redrawing lines never delays a highlight - it's fitted into
  the gaps between wipe steps.
- **Long `.cdg` lines wrap instead of getting cut off**: a lyric line
  longer than a `.cdg` row (48 characters) is split onto two rows at the
  word nearest its middle, keeping its exact word timing - in both the
  classic and page layouts. Your lyrics aren't changed; the pre-export
  checklist now notes it (with the same one-click Split line fix to choose
  the break yourself) instead of warning. Backing lines and single words
  longer than a row still get cut off and still warn.

### Fixed

- **Icons showing as empty boxes** (v0.2.6 regression, most visible in the
  Linux AppImage): the egui 0.37 upgrade made its bundled emoji/icon fonts
  opt-in, so every button and label icon (Play, Undo, Save, ♪, ...) drew as
  a blank box on systems without an emoji font. They're bundled again. Three
  icons that the bundled fonts never covered (the Auto-align wand, the word
  delete ✕ and the help-text ⓘ) now use ✨, ✖ and ℹ instead.

## [0.2.6] - 2026-11-16

A faster-timing release: time every word in one listen with the new
Words tap mode, snap timeline drags onto where words actually start, and
get a real left-to-right wipe in the `.cdg` instead of words popping on.
Also fixes held keys repeating taps, and upgrades the GUI toolkit so
macOS builds work on current Rust again.

### Added

- **Word tap mode**: switch Tap along from **Lines** to **Words** and
  hold Space for each word (or `|` syllable) while it's sung - press when
  it starts, let go when it ends. Every word, and each line's start and
  end, is timed in one listen, with no separate line pass or clicking
  words in the fine-tune panel. Enter redoes the current line from 2
  seconds before it, ◀ / ▶ pick a line, and Ctrl+Z undoes a whole line at
  a time. The big tap button can be held with the mouse too. Remembered
  per computer.
- **Snap to vocal onsets on the timeline**: dragging a line or word
  bubble (or its left edge) snaps its start to the nearest onset - where
  new sound starts in the audio - shown as ticks while you drag, with the
  snapped one marked. Hold Shift (or Alt) to drag freely, or untick
  **🧲 Snap**. Onsets are found from the vocal frequency range of the mix
  while the waveform loads.

### Changed

- **`.cdg` words now wipe instead of popping**: each word (or syllable)
  used to change color all at once when it started. It now wipes left to
  right across the time it's sung - half a letter at a time at 2x size,
  a letter at a time at normal size - matching the video's wipe, for main
  and backing lines. Same file size: each piece of a letter is still
  drawn exactly once, just spread out over the word.
- **GUI toolkit upgraded** (egui/eframe 0.28 -> 0.37, egui_commonmark
  0.17 -> 0.26). macOS builds work on current Rust again, so the
  temporary Rust 1.99 pin is gone from CI and release builds. Building
  from source now needs **Rust 1.95+** (declared in `Cargo.toml`). The app
  stays in dark mode even on a light-mode desktop (newer egui otherwise
  follows the system theme). Remembered side-panel widths may reset
  once after updating.

### Fixed

- **Holding a key no longer repeats it**: holding Space a moment too long
  while tapping used to fire extra taps (start, end, start...) and run
  through lines. Space, Shift+Space, Enter (re-tap), L (loop), the voice
  keys M/F/D/S/B, ?, F1, Ctrl+S and Ctrl+E now act once per press. Keys
  where holding is useful still repeat: ← / → seek, `,` / `.` nudge,
  Ctrl+Z / Ctrl+Y, Delete and Home.

## [0.2.5] - 2026-11-13

A big usability release: the app now walks you through each song, timing
is faster (slow-down, looping, chorus copy, syllables), there are new
export formats (MP3+G zip, subtitles, vertical video, batch export), and
the `.cdg` output is more accurate - lines now appear exactly on time.

### Added

#### Getting started and finding your way around

- **Step bar**: Audio › Lyrics › Tap › Fine-tune › Export across the top,
  ticking off each step and always showing what to do next, with a
  one-click button for it (Load audio, Parse lyrics, Start tapping -
  resuming just before your last tap - Export, Auto-align).
- **Tips toggle**: untick **💡 Tips** to shrink the ~25 always-on help
  paragraphs to one-line summaries, with the full text on each ⓘ. Saved
  per computer; on for a fresh install.
- **Visible feedback**: color-coded status (✔ success, ⚠ warning, ✖
  error), a fading toast for anything other than routine progress, and
  **📂 Open folder** after an export.
- **More keyboard shortcuts + cheat sheet**: `,` / `.` nudge the current
  line's start (Shift: shift the selected lines), Enter re-taps it, Delete
  clears its timing, Home jumps to the start, Ctrl+E opens Export; F1, `?`
  or the new **⌨ Shortcuts** button lists every shortcut.
- **Calmer timing table**: a status dot per row (amber untimed, grey
  estimated words, green fine-tuned), a progress bar with counts above the
  table, and each row's action buttons shown only on the hovered / active
  rows.
- **UI size**: **− 100% +** in the top panel (and Ctrl+= / Ctrl+- /
  Ctrl+0) scales the whole interface, remembered across restarts; the
  accent purple now marks the main actions (Play, Tap, Export) and
  selections app-wide.
- **Export folder remembered** across restarts (if it still exists), and
  **Choose folder…** opens in it.

#### Timing

- **Playback speed (0.5× / 0.75× / 1×)**: slow the song down for tapping
  fast lines or fine-tuning words. Taps record real song time, and tap
  latency compensation scales with the speed. Pitch drops with the speed
  (playback only - exports are unaffected).
- **Loop a line / A-B loop**: "🔁 Loop this line" in the fine-tune panel
  (also **Loop line** next to Speed, or the **L** key) repeats a line with a
  second of lead-in while you click its words, following its timing as it
  changes. **A**/**B** set a free loop anywhere in the song. The loop
  region is shaded on the timeline.
- **One-tap line hand-off (Shift+Space)**: for lines sung straight into
  each other, Shift+Space (or the new "End this line + start the next"
  button) sets the current line's end and the next line's start at the
  same instant, instead of two taps a split second apart.
- **Tap latency compensation**: a "Tap latency (ms)" setting under the
  tap button, subtracted from every live tap (tap-along, re-tap, backing
  lines, fine-tune word/line-end taps) to cancel out reaction time and
  audio output delay. Saved per computer, not per project.
- **Shift selected lines**: "Shift selection ◀ Earlier / Later ▶" above
  the timing table moves the selected lines' start, end and word timing
  together by a set amount - e.g. to fix a song tapped consistently late.
  All-or-nothing: refused if it would overlap an unselected line or go
  before 0:00.
- **Copy chorus timing**: tick a timed chorus, **📋 Copy timing to…**,
  and its line and word timing is copied onto the repeat (found
  automatically) - starting where that repeat's first line is already
  tapped, or tapped live with **⏱ It starts now**. Lines with different
  words get their start/end only.
- **Syllable timing**: mark syllables with `|` (`beau|ti|ful`) to time
  each one separately - its own fine-tune button, timeline bubble and
  wipe timing - while it still displays as one word. Carried through
  LRC2, UltraStar and `.ass` export; auto-align splits each word's time
  across its syllables.
- **Timing table follows the current line**: while the song plays, the
  "Review / fine-tune" table scrolls itself to keep the line being timed
  (the next tap-along line, or the line the fine-tune panel is following)
  in view, instead of tapping running off the bottom of the visible rows.
  A new **Follow current line** checkbox (on by default) turns it off.

#### Preview and checks

- **Exact `.cdg` preview**: a **Video / .cdg (exact)** switch above the
  live preview. The `.cdg` mode decodes the real bytes the exporter would
  write and plays them back in sync - 300x216, 16 colors, real text
  sizing and clipping - re-rendered in the background a moment after any
  change to timing, colors or text.
- **Pre-export checklist**: the export dialog lists warnings and notes
  for what you're about to export - lines too long for a `.cdg` row (with
  a one-click **Split line** that keeps timing and updates the lyrics
  box), characters the `.cdg` font can't draw, lines starting after the
  song ends, lines sung for under 0.3s (likely double-taps), words
  highlighted for under 60ms, and lines still on estimated word timing.
  Each has a **Show** button that jumps to the line. Never blocks export.
- **Color readability checks**: the Colors section warns (⚠ count on its
  header, details inside, and notes in the export checklist) when a
  voice's upcoming/sung colors are too close to see the wipe - including
  colors that round to the same shade in the `.cdg`'s 16-level palette -
  when text is too faint on the background, or when two voices sing in
  nearly the same color. Only voices the song uses are checked.

#### Exports

- **MP3+G `.zip` export**: an option under `.cdg` in the export dialog
  packages `Song.cdg` + `Song.mp3` into `Song.zip`, the format karaoke
  hosts and KJ software import. The `.mp3` can be the original song
  (converted to MP3 if needed) or the instrumental (vocals removed).
- **Subtitle export (.ass / .srt)**: karaoke `.ass` subtitles with a
  word-by-word color wipe (`\kf` tags) in your voice colors, a
  separate style for backing lines and the title card; and plain `.srt`
  (one cue per line) for YouTube captions and any player.
- **Video options**: 720p, a vertical **9:16** shape for Shorts/TikTok/
  Reels (the live preview follows), a **lyric size** slider (60-160%),
  **text outline** and **drop shadow** for legibility over busy
  backgrounds, and an **audio fade-out** at the end. Saved with the
  project; the defaults reproduce the existing video exactly.
- **Outro card**: an optional closing card after the last line until
  the song ends - your own text plus the title and artist - in the video,
  live preview, `.cdg` and subtitles. Saved with the project.
- **Batch export**: export several saved projects at once from the export
  dialog, with the same format choices, each song using its own saved
  colors, video settings, font, background and audio. Name clashes get
  " (2)"; songs that aren't fully timed or are missing audio are skipped
  with the reason.

### Changed

- **Simpler play controls**: one ▶ Play / ⏸ Pause button (replacing
  Play from start / Pause / Resume / Stop) plus ⏮ back to the start, on
  the same row as the seek bar; click the time readout to type a time to
  jump to; Speed and Loop share one row.
- **More readable, color-blind-friendlier default colors** (new projects
  and the presets; saved projects keep their own colors): Duet now sings
  in sky blue instead of orange (orange vs Male's yellow is hard to tell
  apart with red-green color blindness), and Screaming's upcoming text is
  a pale pink/blue instead of a dark red that was hard to read on the
  background (Classic, High Contrast, Sunset, Ocean).
- **Abyssal preset is easier to read**: every upcoming color is brightened
  (same hue) to about 3:1 contrast on its black background - blood red,
  violet, teal, brick and olive all still dark and moody, but readable on
  a TV across a room - with the next-line preview and Female's sung
  magenta nudged up to match.

### Fixed

- **`.cdg` lines appeared ~0.65s late** (and their first word lit ~0.85s
  late): at each line's start the exporter cleared three full rows (192
  packets = 0.64s of stream time) before drawing. Lines are now written
  over the old ones changing only the tiles that differ, redundant tile
  writes are skipped entirely, and the drawing starts early enough to be
  finished exactly at the line's start; the dim next-line preview is drawn
  just after the first word lights. Every `.cdg` export (and the exact
  `.cdg` preview) benefits - re-export older songs to get the fix.
- **Curly quotes, dashes and accented letters were blank in `.cdg`
  exports**: lyrics pasted from lyrics sites (`don’t`, `“...”`, `—`) and
  accented letters (é, ñ, ü, ç, ...) now draw. Latin-1 letters use real
  accented glyphs, punctuation draws as its plain equivalent, and other
  accented Latin letters as their base letter. The lyric text itself is
  never changed. The video export uses the same stand-ins when the chosen
  lyric font lacks one of these glyphs.
- **Wide letters were clipped in `.cdg` exports**: M, W, m, w, B, D, 0, 4
  and other 7-pixel-wide glyphs lost their rightmost column; they're now
  narrowed to fit the 6-pixel CDG tile instead of being cut off.
- **Tap-along could drop a tap after seeking back**: a start tap landing
  before the previous line's tapped end (or an end tap after the next
  line's start, when re-tapping between timed lines) was rejected, losing
  the moment. The tap is now kept and the neighboring boundary adjusted
  to meet it. Typing or dragging a time still rejects overlaps as before.
- The timing table's **-0.1s / +0.1s** nudge buttons could push a line's
  start past the previous line's end (or its own end); nudges are now
  checked the same way as typing a time.
- **UltraStar import kept only whole-word timing**: each syllable note now
  keeps its own time (as `|`-marked syllables), and `~` hold notes extend
  the previous syllable instead of appearing as a literal "~".
- **LRC2 import dropped word timing for lines with tags inside a word**
  (`<..>beau<..>ti<..>ful`): those tags now become syllables.
- The (unused) CD+G "tile block XOR" instruction constant in `cdg.rs` had
  the wrong value (20; the spec's is 38). Nothing used it, so no exported
  file was affected.

### Build

- CI and release builds are pinned to Rust 1.99: Rust 1.100 can't compile
  `objc2` 0.4.1, a macOS-only dependency of `eframe` 0.28 (see
  BUILD_TROUBLESHOOTING.md). Building on macOS from source needs 1.99 until
  `eframe`/`egui` are upgraded.

### Upgrading from 0.2.4

- **Re-export your `.cdg` files** to get the on-time line timing fix -
  older exports show each line ~0.65s late.
- Projects open unchanged: every new setting (video shape/size/effects,
  outro card) defaults to the old behavior, and saved colors are kept -
  only new projects and freshly picked presets get the new default colors.
- `|` inside a word now marks a syllable break (`beau|ti|ful`). Lyrics
  that use `|` for anything else will display without it.

## [0.2.4] - 2026-11-02

### Added

- **Overlapping backing vocals (two-lane duets)**: any lyric line can be
  switched to a backing vocal with the new **Backing** button in the timing
  table. A backing line is timed fully independently of the main lyrics -
  it can start mid-line and run across any number of main lines - for a
  backing vocalist singing/screaming different words behind the lead, or a
  duet where both singers overlap with their own lyrics. Lyric parsing is
  unchanged: backing lines are ordinary lines in the pasted lyrics (type in
  any that are missing and re-parse - timing is kept). Tap-along skips
  them; each has its own Tap start/Tap end button instead. They render in
  their own lane below the main lyrics in the live preview and video
  export, on their own row in the `.cdg` export, and in their own lane on
  the timeline. LRC export interleaves them by time.
- **Backing voice color**: a 6th voice (alongside Default/Male/Female/
  Duet/Screaming) with its own customizable color pair in every preset,
  given to a line automatically when it's switched to a backing vocal.
  Keyboard shortcut **B**. This fills the `.cdg` palette's last two free
  slots.

### Changed

- **The "Echo" backing vocal is replaced by backing lines** (above), which
  aren't limited to their host line's own window. Projects saved with echo
  vocals are converted automatically on load - each becomes a backing line
  right under its old host line, with its timing, voice and text intact
  (the text is added to the lyrics box too).

### Fixed

- **Re-parsing lyrics no longer resets a line's custom singer name or
  Countdown mode** - both are now carried over like the line's timing and
  voice, for unchanged and reworded lines alike.

## [0.2.3] - 2026-10-28

### Added

- **Pop-out preview window**: a "Pop out" button next to the preview opens it in its
  own native window that can be resized or maximized freely - letterboxed to 16:9 on
  black at any shape - for checking lyric timing at close to real video size. Every
  keyboard shortcut (Space to tap/play, arrow-key seeking, undo/redo, the M/F/D/S
  singer keys, Ctrl+S) works while that window has focus too, so you can tap along
  while watching it. Closing the window (or "Bring back") docks the preview back into
  the right panel; it always starts docked.
- **Bigger in-panel preview**: the preview now fills the right panel's full width
  instead of stopping at 480px, and the panel itself can be dragged out to 65% of the
  window. The background image/video frame is rendered at a resolution matched to the
  preview's on-screen size (in steps, so dragging doesn't re-decode it every frame),
  and the countdown dots and spacing scale up with it - a preview at or below its old
  maximum size looks exactly as before.
- **End-time estimates for imported lyrics**: importing a lyric file now makes a
  best-effort guess at each line's end, rather than leaving every line on the generic
  word-count estimate - so auto-align searches a sensible window straight away. Shown
  as the End column's grey "auto" hint (not filled in as a manual end, so tap-through
  still treats those lines as untimed):
  - LRC with line times only: ends just before the next line starts, capped by a
    generous words-per-second limit so a line before a long instrumental break doesn't
    stretch across it. A blank timed line (instrumental marker) counts as the end.
  - Enhanced LRC and KOK with word times: ends shortly after the last word starts.
  - The estimate moves with the line if its start is re-tapped or dragged, and is kept
    when editing the lyrics text box, the same as a manual end. Saved with the project
    (older projects load unchanged).
- **UltraStar note ends imported as real end times**: each line's end is now taken from
  its last note's start + length (previously note lengths were discarded), and filled
  in as an actual End value since it's real timing data rather than a guess.

### Changed

- **Timing-table checkboxes now toggle**: clicking a row's checkbox adds or removes just
  that row, so several rows can be ticked one by one for bulk actions - previously a
  plain click cleared every other selection, and multi-select needed Ctrl/Cmd-click.
  Shift-click still selects a range.
- **Color presets reset a preset font**: switching from the Abyssal preset to Classic,
  High Contrast, Sunset or Ocean now resets the lyric font to the default, instead of
  leaving Nosifer selected until "Reset to default" was clicked. A font you picked
  yourself is never touched - only a preset's own bundled font is reset (including one
  left over from a loaded project).

### Fixed

- **Enhanced LRC files losing all word timing**: a common enhanced-LRC convention puts
  one extra time tag after a line's last word to mark its end. The importer saw one
  more time than words, treated the line as mismatched, and discarded every word time
  on it. Word times are now kept, and that trailing tag is used as the line's real end.

### Security

- **Updated TLS dependencies** used for HTTPS downloads: `rustls` 0.23.46,
  `rustls-webpki` 0.103.16 and `webpki-roots` 1.0.11, fixing RUSTSEC-2026-0346,
  -0347, -0348, -0349, -0381 and -0382 (flagged by `cargo audit` in CI).

## [0.2.2] - 2026-10-01

Covers every change since 0.1.0 (releases 0.1.1 through 0.2.2 weren't recorded
separately).

### Added

- **"Learn the Code" developer guide**: a new code-level, file-by-file walkthrough of
  how this app actually works (`docs/LEARN_THE_CODE.md`), covering the full pipeline,
  every module's purpose/key types/call graph/non-obvious gotchas, the DSP/ML ideas
  behind vocal separation and forced alignment, cross-module data flow and threading,
  end-to-end deep dives, and learning aids (Rust concepts used, how-to recipes,
  practice exercises). Also wired into the in-app Codex as a new "Learn the Code"
  category, split into one chapter per section automatically from that same file - one
  source of truth in both places, not a second copy to drift out of sync.
- **Configurable timing settings**: a "Timing" panel (right sidebar) lets you tune the
  word-pace estimate (seconds per word, and a minimum floor for very short lines) and
  the "get ready" countdown's gap threshold, instead of the fixed values every line
  used before. Defaults are exactly those old values, so a project that never opens
  the panel behaves identically to before this existed; saved per-project.
- **Per-line countdown override**: a "Countdown" column in the timing table lets each
  line force the "get ready" indicator on (even for a short gap, clamped to whatever
  room is actually there), suppress it (even for a long gap), or leave it on the
  automatic threshold above - a ⚠ warns when "Force" won't have much room to work
  with. Respected identically by the `.cdg` export, the video export, and the live
  preview.
- **Selectable vocal-isolation model for auto-align**: a "Vocal model" dropdown next
  to auto-align's Language picker lets you try Kim Vocal 2 (outputs vocals directly,
  rather than deriving them by subtraction like the default Inst HQ 3 does) if a
  particular song's alignment results seem off - a real trade-off (cleaner vocals,
  less clean instrumental if it were used for that), not a strict upgrade, which is
  why Inst HQ 3 stays the default. Scoped to auto-align's own internal vocal
  isolation only - the "Instrumental audio"/"Vocals audio" export checkboxes and
  video export's "Remove vocals" always use Inst HQ 3 regardless of this setting.
- **Compact timing table + sticky selection column**: a "Compact table" checkbox
  truncates long lyric lines in the table (hover a truncated one for the full text)
  instead of letting them widen the whole table, and the row-selection checkboxes
  now stay visible in their own fixed column while the rest of the table scrolls
  horizontally, so you can always tell which rows are selected no matter how far
  right you've scrolled.
- **Two more bundled lyric-text fonts**: Creepster and Nosifer (both SIL Open Font
  License 1.1) join the existing system-font picker as selectable options baked
  into the binary - Nosifer is also the "Abyssal" color preset's own default font
  now, applied once alongside its colors the same way the preset's colors are.
- **DISCLAIMER.md**: user responsibility for the audio/lyrics used with this tool,
  kept explicitly separate from the software's own AGPLv3 license (which governs the
  code, not the copyright status of content you process with it).
- **macOS ad-hoc code signing** for release builds (`signing-identity = "-"`) - fixes
  the arm64 build failing to launch at all ("...is damaged and can't be opened").
  Apple Silicon's kernel-level code-signing enforcement (AMFI) requires at least an
  ad-hoc signature just to load an executable, a stricter check than Gatekeeper's own
  "unidentified developer" warning (which the unsigned x86_64 build only ever hit,
  since it happened to run via Rosetta 2 translation, sidestepping the native-arm64
  requirement entirely) - see README's "Installing a prebuilt release" for the
  (unrelated, still-needed) Gatekeeper workaround this doesn't replace.

- **THIRD_PARTY_LICENSES.md**: full attribution and license details for every bundled
  binary/model (ffmpeg, openh264, LAME, ONNX Runtime, the vocal-separation and
  auto-align models) plus a generated license report for the entire Rust dependency
  tree - confirmed no GPL/AGPL-only dependency anywhere in it. See the README's new
  "How this app stays self-contained" section for the bundled-vs-downloaded summary
  this closes out.
- **Backing/echo vocals**: a line can have a second vocalist's phrase
  attached to it (the "Echo" button in the timing table) that overlaps
  part of it while it's still being sung - typically the last word or
  phrase, echoed by a second singer. Tapped independently (its own
  Start/End, bounded within its host line's own window) and colored with
  its own voice, reusing the existing Male/Female/Duet/Screaming palette
  rather than a new color category. The `.cdg` export draws it on its own
  row directly under the current line, with its own concurrent word-wipe;
  the video export draws it directly beneath the current line at a
  smaller size. Deliberately scoped to fall entirely within its host
  line's own timing window (not a fully independent, freely-overlapping
  line) - see `ARCHITECTURE.md`/the code comments on `BackingVocal` for
  why.
- **"Abyssal" color preset**: solid black background, blood-red unsung/dark
  lyric text, warm gold sung/highlight wipe. The red/gold pair is a
  lightness contrast (dark vs. bright), not a hue contrast, so it stays
  distinguishable under deuteranopia, protanopia, and tritanopia alike -
  every other voice pair in this preset (female, duet, screaming) follows
  the same dim-vs-bright principle and avoids a red-vs-green axis entirely.
  Selectable from Colors -> Preset alongside Classic/High Contrast/Sunset/
  Ocean.
- **Custom lyric-text font**: a searchable picker (Colors panel -> Font)
  lists every font family installed on your system (via `font-kit`) and
  applies your choice to the video export and the live preview. Scoped to
  those two renderers only - the `.cdg` export's font is a fixed 6x12-pixel
  1-bit bitmap tile format sourced from a purpose-built bitmap font, not a
  scalable font renderer, so it isn't something an arbitrary system font can
  reasonably substitute into. Saved with the project; opening a project on a
  machine that doesn't have the referenced font installed falls back to the
  bundled default (DejaVu Sans) and shows a notice rather than failing to load.
- **Bulk voice assignment for the timing table**: each line now has a
  selection checkbox (Shift-click for a range, Ctrl/Cmd-click to add/remove
  one at a time, plus "Select all"/"Deselect all") and a "set voice for
  selection" toolbar - select every line, apply the song's majority voice in
  one click, then fix the few that differ with the existing per-line
  dropdown, instead of setting each line individually. Applies as a single
  undoable action.
- **Save/load project files** (`.abyzl`, JSON): captures the loaded audio's path,
  raw lyrics text, every line's timing/overrides, title/artist, colors, and video
  resolution. Ctrl+S saves (to the current file, or "Save Project As…" if there
  isn't one yet); Ctrl+Shift+S always asks for a location.
- **Crash-recovery autosave**: while there's anything worth recovering, the current
  project is written to a fixed slot in the OS's per-user data directory every 30s
  and on every clean exit that still has unsaved changes (including an accidental
  close, not just a crash). If that slot is still there next launch, a "Recover
  previous session?" prompt offers to restore it before anything else is drawn.
- **"Quit without saving?" confirmation**: closing the window with unsaved changes
  intercepts the close and offers Save and Quit / Quit Without Saving / Cancel,
  instead of silently discarding (or silently relying on the autosave) either way.
- **Auto-pair audio on export**: the loaded audio is automatically copied next to
  whichever of `.cdg`/`.lrc`/UltraStar's `.txt` gets exported (same base filename),
  ready for "MP3+G"-style pickup by karaoke players/games without a manual copy or
  rename.
- **Undo/redo**: Ctrl+Z / Ctrl+Shift+Z (or Ctrl+Y) undo/redo lyrics text, timing,
  word overrides, and singer changes - a capped history of up to 100 steps. A whole
  multi-frame gesture (a drag, a text-field edit, a typing session) coalesces into
  one undo step rather than one per frame/keystroke; a whole "Auto-align words" run
  also undoes in one step.
- **Waveform on the timeline**: peaks extracted from the loaded audio (on a
  background thread) are drawn behind the timeline's bubbles, which now have real
  alpha transparency so the waveform stays visible through them - lets you line a
  bubble up against an actual vocal onset instead of positioning by time alone.
- **Drag-and-drop**: dropping an audio, lyrics, or `.abyzl` project file onto the
  window loads it, the same as the corresponding "Load…" button - each recognized
  by extension, with a full-window "drop it here" overlay while a file is being
  dragged over. Multiple files dropped together are each routed independently.
- **Color presets**: a "Preset" dropdown (Classic/High Contrast/Sunset/Ocean) sets
  all 12 colors at once, so a first-time user never has to touch the individual
  color pickers to get a good-looking result.
- **Singer keyboard shortcuts**: M/F/D/S set the voice (Male/Female/Duet/Screaming)
  of whichever line is next up to tap, or, once everything's timed, whichever line
  the fine-tune-words panel is following - no need to reach for each line's dropdown.
- **Recent files menu**: a "🕘 Recent" dropdown lists recently opened/saved project
  and audio files (persisted across restarts), so returning to a previous session
  doesn't mean re-locating the file in a picker.
- **Automatic section-marker stripping**: pasted/imported plain-text lyrics that
  include Genius-style `[Verse 1]`/`[Chorus]`/`[Instrumental Break]`-style headers
  (a line that's *entirely* wrapped in square brackets) have them dropped
  automatically, the same as a blank line - so copy-pasting straight from a lyrics
  site doesn't turn each section header into an extra line you'd have to time.
- **Automatic word-level timing via forced alignment**: "🪄 Auto-align words" runs a
  wav2vec2-CTC speech model natively (via ONNX Runtime) once per already-timed line,
  restricted to that line's own tapped window, to fill in real word-level timing for
  every word - instead of tapping each one by hand. Nothing to install separately;
  covers 9 languages (English, Spanish, French, German, Italian, Portuguese,
  Japanese, Korean, Mandarin), each downloading its own ~1.2GB model on first use and
  caching it after that. Runs on a background thread with a progress bar; one bad
  line doesn't stop the rest, and the whole run undoes in one Ctrl+Z. See the README
  for an important accuracy caveat (results against a full music mix can be
  inconsistent - a vocals-only stem, via the new "Vocals audio" export, works better).
- **Auto-rewind on edit**: correcting a timestamp (typing a new value, nudging, or
  dragging a timeline bubble) automatically seeks playback a couple seconds before
  the edited point, so you can immediately hear whether the correction landed right
  without manually scrubbing back.
- **LRC / UltraStar export**: the "Export…" dialog can now produce a portable
  `.lrc` (word-level LRC2 by default, with a plain-LRC1 option) and/or an UltraStar
  `.txt` note file - the direct inverse of this app's existing importers for both -
  for using the tapping/timeline/auto-align workflow to time a song without needing
  a karaoke video or disc at all.
- **Fine-tuning timeline**: a kdenlive/karaodeo-style widget at the bottom of the
  window showing one draggable/resizable bubble per lyric line (drag the body to move
  it, an edge to trim start/end independently), plus a row of individual word bubbles
  shown for every line at once. Click or drag empty space to seek/scrub playback,
  scroll to zoom, shift+scroll to pan; the view auto-scrolls to keep the playhead in
  frame during playback. Dragging the first/last word of a line past that line's own
  boundary stretches the line's own bubble to match, rather than being blocked.
- **Two-phase tap-to-time**: Space/"Tap next line" now registers a line's start on the
  first press and its end on the second, instead of only ever setting the start - the
  button/status text says which one (and which line) the next press will set.
  Skipping the end-tap is still fine; it falls back to the automatic estimate.
- **Per-word end times**: the "Fine-tune words" panel gained a Start/End toggle -
  clicking a word in End mode sets when its held-out highlight should stop advancing
  and freeze, instead of it always running until the next word starts. Lets a held
  note followed by a pause render accurately instead of stretching to fill the gap.
- **Manual timecode entry**: the timing table's Start/End columns are now editable
  text fields (`MM:SS.CC`, lenient parsing), so a line's timing can be typed directly
  instead of only tapped or dragged.
- **Start/end overlap validation**: a start or end that would cross a neighboring
  line's *explicitly set* time is rejected with a specific error message (e.g. "Start
  (01:05.50) can't be before the previous line ends (01:06.00)") instead of silently
  applied or silently corrupting the ordering - checked wherever a time is set
  (tapping, the per-row "Tap"/"End of line" buttons, and manual entry).
- **Vocal removal**: "Instrumental audio" and "Vocals audio" export checkboxes
  (standalone `.mp3`/`.wav` each) and a "Remove vocals" checkbox on video export, all
  running the real UVR-MDX-NET-Inst_HQ_3 ML source separation model rather than a
  crude filter - natively, via ONNX Runtime, with the model bundled into every
  installer. Nothing to install separately. Selecting more than one of the three
  together runs separation exactly once and reuses both stems, rather than
  re-running the model per output - see the README's "Removing vocals".

### Changed

- **Auto-align now isolates vocals first**: before running the speech-recognition
  model, auto-align separates vocals from the loaded audio (the same native
  separation "Removing vocals" already uses) and aligns against that isolated stem
  instead of the full mix - the CTC model tracks singing far more reliably without
  instrumentation underneath it. Falls back to the original mixed audio if
  separation itself fails, rather than failing the whole run over what's an
  accuracy improvement, not a hard requirement. Previously this required manually
  exporting a vocals-only file and temporarily loading it in place of the song;
  that workaround is gone.
- **The timing table's own start/end always tracks its outer word timing now**:
  auto-align results, dragging a word bubble on the timeline, and tapping a word's
  time in the "Words" panel all keep a line's own start (first word) and end (last
  word) in sync with whichever word bubble actually moved - previously this only
  worked one direction (pushing a word *out* past the line's boundary stretched the
  line to match, but pulling it back *in* left the line stuck at its old, wider
  bound), which meant fixing the last word after an auto-align run often needed a
  second manual adjustment to the line itself.
- **README split into a quick overview + FEATURES.md**: the full feature walkthrough
  (previously the bulk of a ~700-line README) moved to a new FEATURES.md; the README
  itself is now a ~180-line quick overview plus install/build instructions, pointing
  to FEATURES.md/ARCHITECTURE.md for the rest instead of duplicating it.
- The bundled DejaVu Sans/DejaVu Sans Bold fonts moved to `assets/fonts/dejavu/`
  (alongside the new Creepster/Nosifer fonts, each in their own `assets/fonts/`
  subdirectory) - was directly under `assets/`.
- Corrected the documented minimum Rust version to 1.88 (the real floor, from
  `image`/`libloading`'s own declared MSRV in the locked dependency graph) -
  previously documented incorrectly as 1.75, then 1.85, neither of which was ever
  actually checked against the real resolved dependency versions.
- **`ffmpeg` is now bundled, not a system install**: video export and MP3 stem output
  (vocal removal) both used to require `ffmpeg` installed separately on `PATH`; a
  packaged release now bundles a custom-built `ffmpeg` instead (nothing to install for
  an installed copy of the app - `cargo run` dev builds still fall back to a system
  `ffmpeg` if there's no bundled one). This build is `--disable-gpl` (LGPL v2.1-or-later
  only - no libx264/libx265, which would otherwise put the whole app under GPL by
  extension), with H.264 encoding via [openh264](https://github.com/cisco/openh264)
  (BSD) and MP3 encoding via [LAME](https://lame.sourceforge.io) (LGPL; MP3's patents
  expired in 2017). The H.264 encoder specifically doesn't bundle a self-compiled
  openh264 - Cisco's patent-royalty coverage for it only applies to their own
  separately-distributed binary (confirmed directly against openh264's own binary
  license, not assumed), so `ffmpeg` links against openh264 at build time for the
  headers/ABI only, and the actual bundled/downloaded runtime library is Cisco's
  official binary - the same approach Firefox/Chromium use for the same reason. See
  the README's "Building" section and `ffmpeg_path.rs`.
- **ONNX Runtime now loads dynamically on all platforms, including macOS x86_64**:
  vocal removal and auto-align both switched from linking a downloaded ONNX Runtime
  binary at build time to loading one at runtime (`ort`'s `load-dynamic` feature),
  bundled the same way the ML model weights already are. This closes a real gap -
  ONNX Runtime's own prebuilt binaries don't cover macOS x86_64 (Intel) at all
  (dropped upstream between versions 1.23 and 1.25) - by having the release workflow
  build ONNX Runtime from source for that one target (cross-compiled on an Apple
  Silicon runner) and bundling it exactly like the other three targets' downloaded
  binaries, rather than leaving Intel Mac without these two features or without a
  working build at all. A side effect: `cargo build`/`cargo test` no longer make any
  network request at all (previously `download-binaries` fetched a prebuilt ONNX
  Runtime on every build).
- The live preview now shows the same multi-line verse blocks as the video export
  (previously it only ever showed one current line at a time, like the more
  constrained `.cdg` layout) - see the README's "Live preview vs. the exported file"
  for what this does and doesn't mean for `.cdg` accuracy.
- During a long instrumental break, upcoming lines queued later in the same block now
  hide as soon as the current line finishes (instead of sitting there the whole
  break), and already-sung lines linger briefly then clear too, leaving a blank screen
  until the countdown dots appear - applied consistently across the CDG export, the
  video export, and the live preview.
- Manually-timed words in the live preview are no longer shown underlined - the
  distinction wasn't meaningful to a viewer and looked like a rendering glitch;
  precisely-timed words are just held out for their duration like any other word.
- The timing table's columns are now ordered Start / Lyric / End / Singer / ...
- Three separate export buttons/save dialogs (`.cdg`, `.mp4`, instrumental audio)
  are now one combined "Export…" dialog: pick any combination of outputs (now also
  including `.lrc`/UltraStar), one shared folder/base filename, one progress bar.

### Fixed

- **Packaged Linux releases (`.deb`/AppImage) couldn't find any bundled resource at
  all** (ONNX Runtime, the ML models, ffmpeg) - vocal removal and auto-align failed
  outright with a message telling the user to manually download things a real
  packaged release should never need. Root cause: `cargo-packager`'s actual Linux
  layout installs the binary at `usr/bin/<pkg>` and resources at
  `usr/lib/<pkg>/<relative>` (confirmed directly against a real CI packaging log,
  including that the AppImage build reuses the `.deb` build's own `usr/` tree
  wholesale) - the resource-lookup code never checked that exact path, only ones
  missing the `<pkg>` directory segment.
- **AppImage packaging itself failed** ("Could not find dependency: libopenh264.so")
  - `linuxdeploy`'s own dependency-discovery pass resolves a binary's `NEEDED`
    entries via `LD_LIBRARY_PATH`/system paths, not the `$ORIGIN` rpath already baked
    into the built `ffmpeg` (which only matters once the AppImage actually runs) -
    fixed by exporting `LD_LIBRARY_PATH` to include the bundled ffmpeg directory
    before invoking the packager.
- **openh264 (the build-time-only copy `ffmpeg` links against - see `ffmpeg_path.rs`
  for why the real runtime library is separate) failed to build on macOS arm64**
  (NEON assembly toolchain issue) - fixed by disabling its assembly for just that
  one OS/arch combination (it's never shipped or executed, only linked for
  headers/ABI, so this costs nothing). An earlier, broader attempt at the same fix
  disabled assembly for every platform and broke the macOS x86_64 cross-compile
  build instead, due to an asymmetry in openh264's own `Makefile` (only arm64 gets
  its `-arch` flag unconditionally; x86_64's is nested inside the assembly-enabled
  branch) - narrowed to just darwin/arm64 once that was found.
- `scripts/build-ffmpeg.sh`'s `OPENH264_OS` is now auto-detected using openh264's
  own Makefile formula instead of a per-platform guess (which got Windows/MSYS2
  wrong - its `uname` doesn't actually report "msys"), and both LAME's and
  ffmpeg's own `./configure` invocations now `eval` their extra-flags argument so a
  quoted, space-containing value (e.g. `--cc="clang -arch x86_64"` for macOS
  cross-compiling) survives intact instead of being word-split apart.
- **The background image/video preview could fail outright ("Output file is empty,
  nothing was encoded")** for some real-world video files - particularly ones
  downloaded/remuxed via a tool like `yt-dlp`, which can have a leading stretch
  (e.g. a title card or fade-in spliced in without a full re-encode) that fails to
  decode at all under `ffmpeg`'s default "grab frame 0" behavior, even though the
  rest of the file decodes fine. Now tries a cascade of seek points (0.5s, 3s, 8s,
  15s, then literal frame 0) before giving up, and the resulting error (if every
  attempt still fails) includes each attempt's own diagnostic output instead of
  just the last few lines of the final one, which previously cut off the actual
  cause.
- **Dragging a timeline bubble's edge could grab the whole bubble instead,
  if the very first movement was toward the bubble's interior** (e.g.
  dragging left to shrink from the right edge) - the documented-by-users
  workaround was to drag the wrong way first, then back. Root cause: egui
  only recognizes a drag once the pointer has moved past its own
  click-vs-drag threshold (6px as of egui 0.28), so by the time a drag is
  recognized, the reported pointer position has already drifted a few
  pixels in whatever direction you moved first - and that drifted position
  was what decided whether you'd grabbed an edge or the body. Now classified
  from the actual mouse-down position (`press_origin`) instead, which isn't
  affected by that threshold. Applies to both the line-level and word-level
  timeline bubbles.
- **Re-parsing the lyrics text box wiped every line's timing, even lines
  whose text didn't change.** Clicking "Parse lyrics" after fixing a typo,
  adding a line, or reordering lines used to fully discard and rebuild the
  line list from scratch - a serious problem on any song that was already
  tapped/tuned. Re-parsing now diffs the new text against the existing
  lines (matched by content via a longest-common-subsequence pass, not list
  position, so an insertion/deletion/reorder doesn't smear later lines'
  timing) and carries over as much timing as it safely can: unchanged lines
  keep everything; a line reworded with the same word count keeps its
  line-level timing and whichever words didn't change; a line whose word
  count changed keeps its line-level timing but resets word-level timing
  (there's no sound way to line up two different-length word lists); a
  duplicated line (e.g. a repeated chorus) keeps each occurrence's own
  distinct timing rather than risking a swap. Tapping also now correctly
  resumes at the first still-untimed line after a re-parse, instead of
  always restarting from the top.
- **The "get ready" countdown dots could appear after the last lyric line**,
  counting down toward a line that doesn't exist, whenever there was 5+
  seconds of silence after the song's last line finished (e.g. a long
  instrumental outro). The gap-detection logic had no notion of "is there
  actually a next line" - fixed in the `.cdg` export, the video export, and
  the live preview, all of which draw the dots independently. The screen
  still clears/blanks during that trailing silence as before; it just no
  longer shows dots promising a line that never starts. The pre-song
  (intro) countdown is unaffected - it always has a real target (the first
  line) to count into.
- **The background-video/image preview could show a stale letterbox/
  pillarbox color** after changing the background color picker. The actual
  `.mp4` export was always correct (it never caches this), but the in-app
  preview's cached thumbnail only invalidated on the background file or fit
  mode changing, not the color - so the pad color looked "stuck" even
  though a real export already reflected the new color.
- **Windows release installers/executables showed a generic icon instead of
  the app icon.** `cargo packager`'s `icons` config only ever had a single
  large PNG, which is enough for it to auto-generate a macOS `.icns` and to
  use directly for the Linux `.deb`/AppImage icon, but it has no PNG->`.ico`
  conversion of its own and a raw PNG isn't a valid Windows icon resource -
  so the installer/shortcut icon silently fell back to a default, and
  separately, the compiled `.exe` itself never had an icon resource embedded
  at all (that's outside anything `cargo packager` does - it packages an
  already-built binary, it doesn't modify its PE resources). Fixed both: a
  real multi-resolution `.ico` (`assets/icons/abyssal-cdg-icon.ico`) is now
  listed first in `icons` for the installer/shortcut icon, and a new
  `build.rs` (via the `winresource` crate, Windows-only) embeds the same
  icon plus basic version info directly into the compiled `.exe`.
- Space did nothing once every line had both a start and an end (it only ever
  drove tap-to-time, which had nothing left to do) - it now pauses/resumes
  playback instead once tapping is complete (or starts it, if the song isn't
  playing yet), so fine-tuning with the timeline/word panel doesn't require
  reaching for the mouse just to control playback.
- Word-level timeline bubbles could get stuck with zero room to move: a word's drag
  bounds used to be pinned to its immediate neighbor's position, which by default
  touches exactly where the word itself already sits (no gap), leaving nothing to
  drag. Word bubbles are now bounded by the whole line's own window instead.
- Exporting with some (but not all) lines timed used to silently leave the untimed
  ones out of the `.cdg`/video/LRC/UltraStar output with no warning. Export now
  shows a clear message (and disables the Export button) until every line is timed,
  for any output format that actually uses lyric timing.
- The timing table's Start/End fields were slightly too narrow to show a full
  `00:00.00` value without clipping it.

### Security

- **Path traversal via a shared project's title**: the export dialog's base filename
  auto-filled from a project's `title` field with no sanitization, then flowed
  straight into every export path - a crafted `.abyzl` project (title like
  `/etc/cron.d/evil` or `../../../elsewhere`) could silently redirect exports outside
  the folder actually picked in the dialog. Now reduced to `Path::file_name()` (see
  `sanitize_export_base_name` in `main.rs`) before use.
- **Crash on opening a lyric file with a `"nan"` value**: Rust's float parser accepts
  the literal string `"nan"` (and `"inf"`/`"infinity"`) as a valid `f64`, and the LRC/
  UltraStar/KOK importers didn't reject it - a resulting `NaN` timestamp or BPM would
  panic one of four `partial_cmp(...).unwrap()` sorts the instant the file was opened.
  All three importers now reject non-finite values, and all four sorts fall back to
  `Ordering::Equal` instead of unwrapping, as a second line of defense.
- **openh264 downloaded over plain HTTP**: `ffmpeg_path.rs`'s runtime fallback and
  `release.yml`'s own build-time fetch (which bundles the result into every shipped
  installer) both used `http://ciscobinary.openh264.org/...`. Both now use HTTPS.
  Cisco's CDN confirmed to serve byte-identical content either way.
- **No integrity check on any downloaded binary/model**: openh264 and all 11 ML
  models (both vocal-isolation models, all 9 forced-alignment models, including the
  6 sourced from `FinDIT-Studio` rather than an established uploader) are now checked
  against a SHA-256 hash pinned in this app's own source right after downloading -
  before the file is ever loaded into ONNX Runtime or `dlopen`'d as native code. A
  mismatch deletes the file instead of caching it.
- **Release/CI hardening**: every GitHub Actions release now publishes a
  `SHA256SUMS.txt` alongside the installers, and every action `release.yml`/`ci.yml`
  runs is pinned to a commit SHA rather than a mutable version tag.

## [0.1.0] - 2026-09-13

Initial release.

### Added

- Load an audio file (mp3, wav, flac, ogg, m4a, aac) and paste or import lyrics.
- Import existing lyric files with auto-detected format: LRC (LRC1 line-level and LRC2
  word-level), UltraStar `.txt` (including `P1`/`P2`/`P3` duet-voice mapping), and KOK.
- Tap-to-time workflow: press Space (or click) to timestamp each lyric line while the
  song plays, with seek-bar scrubbing (drag, ⏪5s/5s⏩, arrow keys) to redo a line
  without replaying from the start.
- Per-word fine-tuning panel that follows playback automatically, for overriding the
  automatic word-highlight estimate on specific words.
- Per-line voice assignment (Male / Female / Duet / Screaming) with independent
  unsung/highlight color pairs for duet songs and intense sections.
- Live preview panel that mirrors the exported file's timing/color/layout live, as the
  song plays.
- Fully customizable colors (background, per-voice pairs, next-line preview, title
  card) via color pickers.
- `.cdg` export: a real, spec-conformant CD+Graphics file (24-byte packets, 300/sec,
  6x12 tile graphics, 16-color palette), with 2x-scaled text for the current line when
  it fits, and a "get ready" countdown indicator during long instrumental breaks
  (mid-song or before the first line).
- `.mp4` video export (H.264 + AAC, 1080p or 4K) via an `ffmpeg` subprocess, with
  anti-aliased text, multi-line verse blocks, a continuous pixel-level color wipe, and
  the same title card/countdown/duet-color logic as the `.cdg` export.

### Fixed

- The intro "get ready" countdown (before the first lyric line, for a long
  instrumental intro) no longer silently fails to appear in the `.cdg` export and the
  live preview when no song title/artist is entered - it was only ever gated on a
  title card being shown, which didn't match the documented behavior or the `.mp4`
  export. The threshold check now lives in one shared function
  (`lyrics::countdown_window_between`) used by all three renderers, so they can't drift
  apart again.
