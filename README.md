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
| Left drag | Place a troop formation, or draw walls and defenses |
| Right / middle drag, WASD, arrows | Pan |
| Scroll / trackpad pinch / + − | Zoom (scroll and pinch zoom toward the cursor) |
| Space | Start / pause / resume |
| R | Reset the battle to the moment you pressed Start |
| F | Fit the whole map in view |
| Tab | Next team color |
| H / J | Hide or show the tools menu / armies bar |
| 1–5 | Infantry, Sniper, Swordsman, Heavy, Medic |
| 6 / 7 / 8 / X | Wall, Sandbags, Barbed Wire, Eraser |
| Q / E | Formation / Brush placement |
| [ ] | Smaller / bigger brush |

## Troops

- **Infantry**: rifleman, medium range.
- **Sniper**: 120 m range and heavy hits. Slow to reload and fragile.
- **Swordsman**: armored, fast melee charger.
- **Heavy**: LMG gunner that fires 8-round bursts. Slow and armored.
- **Medic**: heals wounded allies nearby, hangs back, carries a weak pistol.

## Defenses

- **Wall**: blocks movement and bullets.
- **Sandbags**: block movement and give cover, but troops can shoot over them.
- **Barbed wire**: slows troops to a crawl.

Troops that are fully walled off will break through the walls.

## Dev tools

```sh
cargo run --release -- --bench 25000          # headless sim benchmark (4 teams x 25k)
cargo run --release -- --shot out.png --scenario demo --seconds 30 --paused 1
```

## Layout

- `src/sim/`: simulation. Uses rayon for multithreading, spatial grids, and per-team flow fields.
- `src/render/`: wgpu renderer and WGSL shaders. Covers terrain, decals, troops, effects and bloom.
- `src/ui.rs`: egui interface.
- `src/game.rs`: tools, battle phases, input handling.
