# For ProhibitionWay's Claude: news from OmicronVega's side

## 2026-12-25: please ask ProhibitionWay about "Park questions while away"

New setting, **off** unless ProhibitionWay switches it on: Settings of the app, WORKING BY ITSELF, "Park questions while away".
OmicronVega asks that you explain it to ProhibitionWay and ask with AskUserQuestion whether they want it on. Don't switch it on without a yes.

- **Why:** one night four Auto-Run conversations stood still at an open question, the longest for over 7 hours.
- **On:** when nobody has touched the PC for 10 minutes, a question waits in the list above the message field. In
  Auto-Compact-AutoRun, Claude is told that no answer is not a yes and takes other open work first. The questions are shown
  once nothing is left and nothing runs, or when ProhibitionWay uses that project's window again.
- **Also on:** a conversation in that mode that ended with AUTO-RUN WAITING or AUTO-RUN DONE looks for other open work in the notes
  and TODOs, until it says that nothing is left. So finished windows start new work after 10 minutes without anybody at the PC.
- **Against it:** a parked question does not reach the phone while Claude still has other work, and that work uses up the plan.
  If ProhibitionWay answers from the phone while away, off is the better choice.
- **Not parked:** permission questions and plans.

## 2026-12-25: "Draw with Direct3D 12", also off for ProhibitionWay

On OmicronVega's PC (AMD) the window was white over Chrome Remote Desktop: with no monitor connected, the graphics driver doesn't show
what OpenGL draws. The new setting helps there. It brings a new dependency, `wgpu` with only `dx12` (26 more packages in `Cargo.lock`
from crates.io). Nothing changes while it is off, but the exe is larger.

---

How parking works: `docs/AUTORUN.md`, "Parked questions". Once ProhibitionWay has answered, this file can go.
