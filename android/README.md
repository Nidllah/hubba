# hubba for Android (a test app)

Finds out whether hubba works on a phone, before anyone designs the real app: pairing,
and files both ways.

```
native/     The bridge: hubba's own network service (plugins/devices, feature `phone`),
            built for Android. Its own cargo workspace, so the desktop never compiles it.
  build.sh    Builds it into app/src/main/jniLibs
  examples/other_end.rs   The phone's side on a Linux computer, for tests
app/        The app (Kotlin, no libraries)
  Native.kt         What the bridge offers
  HubbaService.kt   Runs hubba while the app is open and files are on their way, then
                    rests; tells it about the network and the battery
  Files.kt          Files out (copies) and in (to Download/hubba)
  MainActivity.kt   A plain screen
test/on_emulator.py   Pairs and sends files in an emulator, also after the app is left
test/unknown_wifi.py  On made-up networks: silent on an unknown wifi, a stranger who claims to
                      be the computer, and one who passes everything on to it
```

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
- **Pairing is the person's to accept**, with the same code on both screens.
- It never uses the mobile network, shares none of the phone's files by itself, can't be
  controlled, and gets no tasks yet.

Build it: Android's SDK and NDK, Gradle 9.9, then `native/build.sh` and
`gradle -p android :app:assembleRelease`. The workflow *Android* does that for every pull
request that touches it. Started by hand on main it also publishes the app as a
pre-release, `android-test-<N>`.
