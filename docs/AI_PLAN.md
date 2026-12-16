# AI battle plan: fun to watch, fun to play, no bugs

Status: written 2026-12-16, to be carried out in later sessions. Work through the phases in order. Each phase ends with its checks passing, a benchmark, and a commit.

## What "perfect" means here

A battle is good when:

1. **Nobody looks broken.** No troop:
   - walks back and forth;
   - stands still while being shot;
   - stands at a wall it can't pass;
   - spins on the spot;
   - pushes into its own side.
2. **Every move has a reason you can see.** Flanks go round and hit the side. Blocks advance, fight, fall back when scared and rally. Snipers hold back. Medics follow the wounded. Tanks lead.
3. **Battles end.** No stalemate where two armies stare at each other forever. A fort either holds or falls.
4. **The player matters.** Orders given by the player (and their driven troop) are followed at once and are never undone by the AI.
5. **It stays fast.** A 100k-unit step stays within 3% of the last pushed build. The target is 120 fps; 60 fps is the floor.

The existing rules still hold:
- the commander knows only what its side has seen;
- fear means falling back, then rallying;
- the General stays behind the line with guards and is the top target;
- under fire counts as contact;
- carriers rest between trips.

## Progress

2026-12-16:
- Phase 0 is mostly done:
  - all battles are in one list (`battles()` in `src/sim/lab.rs`) and run in parallel;
  - `LAB_RUNS=n` averages n runs;
  - the scoreboard has measures for spinning, stand-offs and how each battle ends;
  - `scripts/lab.sh` measures the last commit and this tree with the same lab code and lists what moved beyond the noise (`scripts/lab_compare.py`);
  - `lab_fuzz` plays random battles and flags rule breaks.
  - Still to do: thresholds for the fuzz flags, and checks for friendly pushing and ignored orders.
- Phase 1 fixes so far:
  - medics keep to one fighter;
  - troops in a standing block face its front;
  - shooters look for a new target the moment theirs falls;
  - guards help friends near them;
  - tank blocks go through a long wall instead of round to a far gate;
  - engineers on the move don't stop to sandbag;
  - scouts: no spinning in big packs, no running from enemy scouts (they run from where most of the enemy is);
  - troops keep to the enemy they're after unless another is clearly nearer (the target search used to give up before reaching it, so they flicked between targets and spun);
  - facing: a block on the march faces the way it goes, a slow drift doesn't turn anyone, a medic faces the way its fighter does.
  - shooters in a block no longer keep a pace of room from each other as they fire (wider than the ranks, so the whole block shuffled);
  - a medic following a fighter in a block waits behind the block, not in among its ranks.
- Phase 2 so far: troops that break and run show a white flag over their heads until they rally.
- Tried and dropped (measured, no gain): a last stand for a beaten army (lopsided fights are over before it would start); pushing overlapping standing blocks apart (it made them drift); ending the gather early (the long "stand-offs" in the sweeps are just blocks walking the last 100 m).
- Phase 3 so far (all passing, no fixes needed): settings at extremes (spacing and block size 0, negative, huge; tiny and huge maps, 40 rivers), editing mid-battle (walls painted over troops, blocks' men erased, undo and redo), and a 30-minute run with barracks on both sides (`long_run`, ignored by default): step time and block count flat throughout.
- Known measuring quirk: after a kill, troops have no target until their next look round (up to 0.4 s), which counts as idle under fire. Looking again at once made sniper blocks turn about more, so it stays.
- Found and left for Phase 2: in the big Red Fort, blocks queue along the wall to the gate (not under fire). The cure is a siege that uses more than one way in.

## Phase 0: measure first (the harness)

Single lab runs vary by about ±50% when troops are moved a few centimeters, so one run proves nothing. Before changing any behaviour:

- **Averaged lab report.** Turn `jit.sh` (4 jitters, averaged) into a lab mode, `LAB_RUNS=n`. It runs each battle n times with different jitter and prints the mean and spread of each metric.
- **One scoreboard per build.** `cargo test --release lab_report -- --ignored --nocapture` writes `target/lab/<commit>.tsv`. A compare mode prints the old build against the new one and flags any metric that moved by more than its spread.
- **Invariant checker.** Run it every tick in lab battles (debug and lab only, never in the game). It counts:
  - **back-and-forth:** a troop reverses its heading more than 3 times in 10 s while not fighting;
  - **idle under fire:** a troop has not moved, shot or taken cover for 2 s while hit;
  - **wall-stuck:** a troop pressed into a wall it can't break, for 3 s;
  - **spin:** a troop turns more than 720° in 5 s;
  - **friendly push:** a block's members overlap their own side for more than 2 s;
  - **stalemate:** no damage dealt by anyone for 60 s while armies are within 150 m;
  - **ignored order:** a player order not started within 1 s.
- **Battle set.** Covers each problem we know about:
  - the user's presets: Teeny Red Fort, Red Fort;
  - the stock battles: sweep, three, north–south, four-way, railguns, generals;
  - new ones: snipers and medics in the open, tanks against a long wall, 8-team free-for-all, one huge 100k block war, a player-driven troop in a crowd.
- **Fuzz battles.** Random armies (kinds, sizes, teams 2–8) on random terrain, 50 seeds, run through the invariant checker. Any seed that trips an invariant is saved as a named lab case and becomes a regression test.

Done when: the scoreboard is stable to within 10% between runs of the same build, and every invariant is counted for every battle.

## Phase 1: fix what's known to be wrong

Each fix gets a regression test that fails on the old code, as now.

1. **Shuffling in Red Fort fights.** 40–60 troops step back and forth on the spot under fire.
   - Trace a few with `LAB_UNIT`.
   - Suspects:
     - cover choice flipping between two spots of near-equal score (needs hysteresis like `SWITCH_FOE`);
     - the danger cost in the team flow field moving the downhill direction every time a shell lands;
     - `making_room` pushes against the crowd.
   - Fix the cause rather than damping the symptom.
2. **Sniper and medic jitter in the open.** About 1.5% of their time.
   - Snipers: the keep-distance band is probably too thin, so they step in and out of it. Give it a dead zone.
   - Medics: their target changes as patients heal. Keep the current patient unless a new one is much worse off.
3. **Tanks slide along walls to the gate instead of breaking through.**
   - Give the route a cost for a breakable wall that matches how long the tank needs to break it.
   - Once a tank is committed to a breach, it keeps to it.
4. **Last of the up-down.** Medics were the biggest cause: they switched every second between fighters to stay behind, which was fixed 2026-12-16. It is down to 0.08 turns per troop-minute in the three-army test. Go after the rest with the 8-team free-for-all and fuzz cases (foe choice with many enemies, groups splitting).
5. **Defenders who stand by while friends are killed.** Reported by the user on 2026-12-16.
   - Guards take on only enemies near their flag or their own spot, ones attacking the flag, or ones already in range. So an enemy killing friends just outside that zone is left alone.
   - Fix: a guard helps any friend within 45 m of it, or of its spot, against whoever is shooting that friend, as long as the shooter is within 100 m of the flag. Afterwards it goes back to its spot.
   - Also check: garrisons from barracks set to defend; guards on walls while the yard is stormed; guards in a fort whose flag is far from the fight.
6. **Carrier edge cases.** Re-check boarding loops with the new fuzz battles: rest time, 60 m gain, full carriers, a carrier dying with troops aboard.

## Phase 2: make fights read well (fun)

- **Clear fronts.** Blocks form a line facing the enemy before contact, not a blob. Reserves wait behind the line and feed into gaps.
- **Flanking that lands.** A flank picks a side, goes round out of sight where it can, and hits together. If it is found on the way, it fights (already fixed) and the commander learns the flank was seen.
- **Visible morale.** Scared troops fall back in a body, not one by one. They rally at the General or behind cover, then go back in. Break and rally should be easy to see happen.
- **Decisive endings.** When one side is clearly beaten (strength under 25% of the enemy's that it knows of), it pulls back to its fort or rallies for a last stand rather than trickling in. The winner pushes on instead of stopping.
- **Combined arms.** Tanks lead, infantry follow behind them, snipers and railgunners take high or far spots, and medics stay a few meters behind the line. Each kind's place comes from one table, so balance changes stay in one spot.
- **Sieges.** Attackers gather out of range, pick a breach (wall weak point, gate, bomber hole), go in together and push through. Defenders man the walls and plug the breach.

Each item gets a lab measure (for example, the time from first contact to one side breaking, or the share of a flank that arrives together), plus a before and after screenshot set from `--shot`.

## Phase 3: no bugs at the edges

- **Settings at extremes.** Settings have no limits, so fuzz them too: 0 and huge speeds, ranges, HP, morale and unit counts. The AI must not panic, divide by zero or freeze.
- **Map edges and terrain.** Troops at the battlefield edge, in water or rough ground, and in fully walled pockets with no way out. They must wait sensibly, not shake.
- **Player interaction.** Editing walls mid-battle, deleting a block's leader, undo and redo, and driving a troop through friends. The AI recomputes calmly.
- **Long runs.** 30-minute battles with no growth in memory or step time, and no stuck state left over.

## Phase 4: keep it fast

- Benchmark 100k units (`--bench 25000`) after every phase and compare with the pushed build. Budget: +3% per phase, and the total must stay within the 60 fps floor.
- New per-tick work runs per block or per commander, not per troop, wherever possible. Per-troop work stays O(1) using the grids already there.
- The invariant checker is compiled out of the game build.

## How each change is accepted

1. A regression test for the bug, failing on the old code.
2. The averaged scoreboard against the pushed build. No metric worse beyond its spread.
3. The user's presets played in the lab, plus a screenshot check of the scene.
4. The full test suite passes and the benchmark is within budget.
5. A report to the user with the numbers: what was tested and what changed.
