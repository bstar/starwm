# Project test desktops · Mystical Eve Android pilot

**Proposal.** Develop in STAR/FLUX. Choose **Test Desktop** on a project to open its build in a named Playtronics desktop. Return to an active run with one click. Keep the terminal and agent visible for debugging while the build, device window and test tools stay together. The first pilot targets Mystical Eve Android with iOS as the behavioral reference.

## What works today

```sh
starport desktop --session eve-android
starport desktop --session eve-android --attach-only
```

The first command creates or resumes a 1080p desktop. The second requires it to exist. For a remote Linux build host add `--ssh HOST` to either command. The existing STAR/SCREEN recorder is available through **REC**. Disconnect finishes a take and leaves the desktop running. The desktop separates windows and input. Trusted processes can still access the user's files and services. Use a separate account or VM for untrusted builds.

## Interaction to build

1. **Open** resolves the host, FLUX project ID, canonical checkout, worktree and target to one stable session. Use a short collision-checked name. Show the host, branch, commit and target in the menu. Treat a disconnected viewer and a stopped desktop as separate states.
2. **Build and run** builds in the project checkout, streams output to a dedicated FLUX task and stages a versioned artifact. Launch through a host-side helper inside the named desktop. Validate the session and display before spawning. An unavailable display must fail closed. Do not fall back to the login display, the user's browser profile or an existing single-instance application.
3. **Rerun** updates only that target. A failed build leaves the last working app visible. For Android keep a warm development emulator and install with retained data. Offer a separate clean fixture run. Desktop and game targets get a run-owned process group and private profile.
4. **Review** shows the last build, logs, screenshots and recording from the same run. A failed comparison links back to its route and fixture. Keep recordings opt-in. Use synthetic data and omit credentials, real conversations and microphone input from routine evidence.
5. **Disconnect** closes the viewer. **Stop run** stops the owned build or test target. **End desktop** is an explicit action with a list of affected apps and unsaved recordings. Reap orphaned resources only after verifying owner, host, run ID and process start time. Preserve FLUX terminals, unrelated emulator instances and other desktop sessions.

Keep the old App Space data available until a project has passed a create, reconnect, rebuild and stop cycle. No automatic migration or deletion of saved app targets.

## Mystical Eve pilot

The audited checkout is `~/projects/EVE/eve-convex` at `f0d3112d`. A previous Kotlin/Compose app survives in the untracked-files parent of local stash `d91152a4`. Its October audit, source and old APKs are historical evidence. Confirm the object IDs locally before recovery.

```sh
git show d91152a4^3:android/README.md
git show d91152a4^3:docs/audits/2026-10-01-native-android.md
git ls-tree -r --name-only d91152a4^3 -- android
```

1. Start a separate worktree from reviewed current main. Recover the Android sources, instructions, build tooling, CI and generator selectively. Keep the stash intact. Applying it wholesale would also restore unrelated deletions and stale contracts. Regenerate Kotlin models against the current mobile v1 snapshot and check code generation before changing the UI.
2. Rebuild provider-free guest, customer and advisor previews. Start one test device per run with isolated writable AVD data, an allocated emulator port pair, a private ADB server and an explicit emulator serial. Verify the serial and expected package before install, input, reset or shutdown. Never target an arbitrary attached phone. Check acceleration and graphics on the host. If the emulator UI cannot open on the nested display, run it headless and place a display client inside Playtronics. See the [emulator command line](https://developer.android.com/studio/run/emulator-commandline) and [ADB device targeting](https://developer.android.com/tools/adb).
3. Freeze an iOS reference commit and capture approved screenshots and interaction steps on a Mac using the current `ios/App/PreviewFixtures` and `AppConfig.swift` launch arguments. Compare equal roles, data, locale, time zone, date and text scale. Store the fixture ID, platform, source commit, screenshot, expected result and actual result together. Review screen content, hierarchy, actions, accessibility and transitions. Allow platform-native navigation and safe areas.
4. Start with a fresh install. Reproduce the current versioned adult consent gate, required agreement and disclosures, including recording and OpenAI. Check refusal, acceptance, subsequent launch and an upgrade from the old boolean. Fixture shortcuts bypass this gate. Add an explicit test for it. Then compare Home, Advisors, Astrology and signed-out You.
5. Continue with discovery, profiles, pricing, reviews and queue states, guest tarot, signed-in You and advisor Suite. Test marketplace visibility and user permissions separately. Verify amounts, server timing and idempotent actions from fixtures before introducing live providers.

**Pilot exit.** Show two simultaneous worktrees with separate devices and no windows escaping to the host. Reconnect after dropping SSH. Fail a build, rerun successfully, check fresh consent and repeat the role smoke tests on API 26 and 36. End one run while the other and the FLUX terminal continue. Record CPU, GPU, resident memory and remaining processes before startup, during use and after repeated teardown.

**Before a live release.** Review platform-specific foreground reporting and minimum-client requirements. The audited foreground endpoint identifies iPhone traffic. Reassess authentication, calls, notifications, verified links, payment eligibility for retained records and native library compatibility with 16 KB pages. The October smoke results do not clear those decisions.
