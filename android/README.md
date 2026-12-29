# hubba for Android

Sends pictures, files and copied text to the person's own computers and takes what comes
from them, over their own wifi. The second tab is the task boards, kept the same as on them.

```
native/     The bridge: hubba's own network service (plugins/devices, feature `phone`) and
            task boards (plugins/tasks/src/phone.rs), built for Android. Its own cargo workspace, so the desktop never compiles it.
  src/look.rs The desktop's themes, as the app draws them: colours, corners, sizes, fonts
  build.sh    Builds it into app/src/main/jniLibs
  examples/other_end.rs   The phone's side and a task board on a Linux computer, for tests
app/        The app (Kotlin, no libraries)
  Native.kt         What the bridge offers
  HubbaService.kt   Runs hubba while the app is open and files are on their way, then
                    rests; tells it about the network and the battery
  Files.kt          Files out (copies) and in (to Download/hubba)
  History.kt        What was sent and received ("Latest")
  Updates.kt        New versions of the app: finds, downloads, checks and installs them
  Boards.kt         The task boards as they are now, and what the person does with them
  Look.kt           The theme, from look.rs. Nothing else in the app knows a colour or a font
  Ui.kt, Icons.kt   What pages are built of, drawn in that theme
  Pages.kt          The pages: Devices, Add a computer, the pairing question
  Settings.kt       Settings: a menu, and a page for each part
  Themes.kt         Which theme is in use, and choosing one
  Tasks.kt          The Tasks tab, and an open task
  Swipe.kt          Swipes to the side: to the next column, and cards that are held and thrown
  Card.kt           What an open task is on: half the screen, or swiped up to all of it
  Chat.kt           The chat with the assistant on one of the computers, over the page
  Written.kt        A text that becomes a field when it is pressed, and saves itself
  MainActivity.kt   The two tabs, and what needs the phone: picking files, the camera…
  ShareActivity.kt  The sheet on top of another app when the person shares to hubba
new-key.sh, sign.sh   The key every version is signed with (see Publishing)
test/on_emulator.py   Updates an older version to this one from a pretend GitHub, pairs, sends files, uses the task board and chats with a pretend assistant in an emulator, also after
                      the app is left and without wifi, and shares to it while it rests
test/unknown_wifi.py  On made-up networks: silent on an unknown wifi, a stranger who claims to
                      be the computer, and one who passes everything on to it
```

A page says what is on it now, as a list of `Item`s, every time something changes. An item
is only built again when its `looks` change.

**The themes** are the desktop's, except hubba's own two: a new one there is in the app too.
It only needs a style in `res/values/themes.xml`, for the moment before the app is drawn (a
test says so).

What the phone does differently is in `plugins/devices/src/phone.rs`. Everything else, the
protocol and the pairing with it, is the desktop's own code.

- **On a wifi nobody said anything about it stays silent**, and only knocks on the computers
  it is paired with, on that same wifi (`net::Use::Quiet`). They prove who they are before
  the phone says anything, so it needs no answer about the wifi to work at home. Someone in
  between could pass the traffic on to the real computer, so a computer that answers doesn't
  prove that this is home, and nothing more is opened because of it.
- **To look for new computers it asks whether the wifi is the person's own.** Android doesn't
  tell apps the router's hardware address, so the answer only counts until the phone leaves
  the wifi (`PhoneNetwork::connection`).
- **It looks for its own new versions on GitHub** while it is open, at most every six hours,
  as the desktop does (it can be turned off in Settings). That goes over the wifi's internet
  and shows nothing to the others on the wifi.
- **Pairing is the person's to accept**, with the same code on both screens.
- **The assistant runs on a computer**, and the phone only shows the chat: a round button that
  is there while a paired computer lets this phone use its assistant. What it says and what a
  press does is in `crates/hubba-core/src/chat/phone.rs`, with tests. Through it the assistant
  can send text to another device, after the person's yes, and nothing else.
- It never uses the mobile network, shares none of the phone's files by itself, and can't be
  controlled.

The task boards are the desktop's own code too (`plugins/tasks/src/phone.rs`), with the same
files and the same rules for what was changed in two places.

- **They work without a computer and without wifi.** Changes go across the next time.
- **A phone never makes the first board.** It could take the place of one that hasn't come
  across yet, so an empty phone waits for the computer's.
- Only the pictures of the open task are fetched. Old Done tasks are left to the computers
  to put away, and which of two versions to keep is chosen there.

Build it: Android's SDK and NDK, Gradle 9.9, then `native/build.sh` and
`gradle -p android :app:assembleRelease`. The workflow *Android* does that for every pull
request that touches it.

## Publishing

The app has its own version, apart from the desktop's. Raise `versionName` in
`app/build.gradle.kts`, rewrite `RELEASE-NOTES.md`, merge, and start the workflow *Android*
by hand on main, once the maintainer has said yes. It tries the app and publishes it as
`android-<version>`, always as a pre-release: "latest" on GitHub is the desktop's.

The app finds it by its tag, `android-` and three numbers, and shows the points (`- `) in
the release notes as what is new. It compares the file with GitHub's checksum. Someone who
took over the GitHub account could change both, but not the key: Android refuses the file.

Every version is signed with the same key, or Android refuses the update. The key is in
GitHub's environment `android-release` (`ANDROID_SIGNING_KEY`: a PKCS12 file in base64, and
`ANDROID_SIGNING_PASSWORD`), which only opens for main, with a copy at the maintainer's. It
is never in the repository, a log or an artifact.
`signing-certificate.sha256` is its public fingerprint, and a version with another one isn't
published. `new-key.sh` made it. If the key is lost, everyone has to uninstall the app once
and pair again.
