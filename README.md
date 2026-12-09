# WarX

Top-down mass battle sandbox. Place armies for up to 8 color teams, build walls and defenses, press **Start Battle**, and watch them fight. Built to handle about 100k troops at once.

## Run

```sh
cargo run --release
```

The first build takes a minute or two. After that it's fast.

## Controls

| Input | Action |
|---|---|
| Drag with nothing selected | Move the map |
| Two-finger trackpad swipe, right / middle drag, WASD, arrows | Move the map |
| Pinch / mouse wheel / + − | Zoom (toward the cursor) |
| Pick a troop or defense, then drag | Place it. The tool is put away afterwards |
| Hold Shift while placing | Keep the tool selected to place more |
| Esc, or click the selected card again | Put the tool away |
| 1–7 | Infantry, Sniper, Swordsman, Heavy, Medic, Rocket Soldier, Engineer |
| 8 / 9 / 0 | Tank, MG Nest, Mortar Nest |
| Z / C / V / X | Wall, Sandbags, Barbed Wire, Eraser |
| Q / E | Formation / Brush placement |
| Space | Start / pause / resume |
| R | Reset the battle to the moment you pressed Start |
| F | Fit the whole map in view |
| Tab | Next team color |
| H / J | Hide or show the tools menu / armies bar |
| M | Mute / unmute |

The game opens zoomed in close enough to see individual soldiers. Press F to see the whole map.
While you drag a formation, faint outlines show where each troop will go. The eraser works the same way:
drag a box and everything inside it is removed.

## Presets

Place your troops and defenses, type a name under **Presets** in the left menu, and press **Save** (or Enter).
Click a saved preset to load that exact layout. Click × and then **Delete?** to remove one.
You can only save before a battle starts. If a battle is running, press Reset first.
Presets are stored in `~/Library/Application Support/WarX/presets/`.

## Troops

- **Infantry**: rifleman, medium range.
- **Sniper**: 120 m range and heavy hits. Slow to reload and fragile.
- **Swordsman**: armored, fast melee charger.
- **Heavy**: LMG gunner that fires 8-round bursts. Slow and armored.
- **Medic**: heals wounded allies nearby, hangs back, carries a weak pistol.
- **Rocket Soldier**: anti-armor rockets that wreck tanks and nests, but are poor against infantry.
  Picks armored targets first.
- **Engineer**: builds and repairs. It constantly weighs what's most useful: repairing a damaged
  tank or nest, walling off a mortar nest, sandbagging an MG nest, fixing damaged defenses,
  digging in early in the battle, or shooting back when an enemy gets close.
- **Tank**: heavily armored cannon. Shells explode on impact, hurting every enemy nearby and smashing defenses.
  Drives over barbed wire and grinds through sandbags and walls.
- **MG Nest**: fixed, fortified machine gun that fires long bursts.
- **Mortar Nest**: fixed. Lobs shells over walls at long range, but can't hit anything closer than 28 m.

Ranged troops placed right behind sandbags dig in and hold that position, letting the enemy come to them.
If no enemy shows up for 25 seconds, they leave cover and advance.

## Defenses

- **Wall**: blocks movement and bullets.
- **Sandbags**: block movement and give cover, but troops can shoot over them.
- **Barbed wire**: slows troops to a crawl.

Troops that are fully walled off will break through the walls.

## Dev tools

```sh
cargo run --release -- --bench 25000          # headless sim benchmark (4 teams x 25k)
cargo run --release -- --shot out.png --scenario demo --seconds 30 --paused 1
cargo run --release -- --export-sounds sounds/                # write every synthesized sound as a WAV
```

## Layout

- `src/sim/`: simulation. Uses rayon for multithreading, spatial grids, and per-team flow fields.
- `src/render/`: wgpu renderer and WGSL shaders. Covers terrain, decals, troops, effects and bloom.
- `src/ui.rs`: egui interface.
- `src/game.rs`: tools, battle phases, input handling.
- `src/audio.rs`: procedural gunfire and battle ambience (cpal).
- `src/presets.rs`: saving and loading layouts.
- `TODO.txt`: ideas for later.
