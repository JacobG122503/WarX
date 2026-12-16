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
| Click a troop with nothing selected | Follow it with the camera (Esc, F or moving the map stops). TAKE CONTROL plays as it |
| Two-finger trackpad swipe, right / middle drag, WASD, arrows | Move the map |
| Pinch / mouse wheel / + − | Zoom (toward the cursor) |
| Pick a troop or defense, then drag | Place it. The tool is put away afterwards |
| Hold Shift while placing | Keep the tool selected to place more. Letting go puts it away |
| Esc, or click the selected card again | Put the tool away |
| 1–7 | Infantry, Sniper, Swordsman, Heavy, Medic, Rocket Soldier, Engineer |
| 8 / 9 / 0 | Tank, MG Nest, Mortar Nest |
| Z / G / C / V / X | Wall, Half Wall, Sandbags, Barbed Wire, Eraser |
| P | Shotgunner |
| U / I | MG Truck, Mortar Truck |
| N | Scout |
| K | Suicide Bomber |
| B | Barracks |
| L | Flag |
| O | Fort |
| T | Edit: click a troop or drag a box over several to select them, then change them |
| ` | Duplicate: click a troop to place more just like it |
| (click only) | Flamethrower, Troop Carrier, Land Mine, General, Terrain Editor |
| ⌘Z / Shift+⌘Z (Ctrl+Z / Ctrl+Y) | Undo / redo edits made before the battle |
| Q / E | Box / Brush placement |
| Space | Start / pause / resume |
| R | Reset the battle to the moment you pressed Start |
| F | Fit the whole map in view |
| Tab | Next team color |
| H / J | Hide or show the tools menu / armies bar |
| Y | Show or hide what the selected team's side knows. Ground none of its troops can see right now is darkened. Enemies it sees are filled amber, and ones it only remembers are outlined, fading as the sighting gets old. Where it knows the enemy's fire reaches is tinted red inside a red edge. Walls it hasn't seen are pale, and a ring marks where its flanking group is going. A label at the top names the side and what its commander is doing: under fire, siege, regrouping, gathering, reserve held back, flanking |
| M | Mute / unmute |

The game opens zoomed in close enough to see individual soldiers. Press F to see the whole map.
Picking a troop or defense opens its placement options in a small window at the top left of the map. Troops have
four placement modes:

- **Box** (default): drag a rectangle and it fills with a grid of troops.
- **Formation**: drag a rectangle and it fills with separate square blocks of troops, like a marching
  army. The Block slider sets how many troops are on each side of a block. The blocks march in step,
  reform after going around walls and fire in their ranks. A block only breaks up when it charges,
  is overrun, has lost 70% of its troops, has to storm a gap it can't fit through, or has been stuck
  behind a block that's fighting for a few seconds.
- **Brush**: paint troops on as you drag.
- **Single**: one troop per click.

While you drag a box or formation, faint outlines show where each troop will go. The eraser works the
same way: drag a box and everything inside it is removed.

Troops spread out over the enemy line rather than all going for the nearest few enemies. They prefer
enemies straight ahead and ones few others are already fighting, so fronts meet as lines instead of
wedges.

## How armies fight

Each team has an unseen commander who runs the army as a whole. It only knows what its troops have seen:

- **The ground.** A side doesn't know about walls, half walls, sandbags or wire until one of its troops
  sees them, and plans its routes as if they weren't there. A wall deep inside an enemy fort is news to
  the attackers when they get a look at it. Troops can see 120 m over sandbags, half walls and wire, but
  not through walls or trees. A side knows its own ground within 120 m of its flags and around where its
  troops start. Whatever one troop sees, its whole side knows at once. Anything built or knocked down
  is news again to every side that didn't see it happen.
- **The enemy.** The commander knows how strong the enemy is wherever its troops can see them. Elsewhere it goes by
  what it last saw there, which fades: half of it is forgotten in 40 seconds. A garrison behind walls
  stays unknown until someone sees in through a gate, a breach or over a low wall.
- **Under fire.** Once the enemy hits any of its troops, from however far off, the army counts as in
  contact for the next 4 seconds. Nobody gathers, waits in reserve or regroups while being shot: a block
  that's being hit with nobody to shoot back at goes in rather than stand there.
- **Gathering.** When the leading troops get far ahead of the rest, they stop and wait for the army
  to come up level with them before going on. They wait out of reach of the fire the army has felt,
  and go as soon as they make contact. Engineers dig in behind sandbags while they wait.
- **Lanes.** The army spreads across the width of the enemy line instead of funnelling into one spot.
- **Flanking.** In an army of 40 or more, about one troop in five swings wide around the side of the
  enemy line while the rest hold it in front, then turns in. It goes around the end of the line the
  commander has seen to be weaker.
- **Reserve.** An army of 80 or more facing an enemy it has seen to be at least half its strength
  holds about a sixth of its foot soldiers (not snipers) 70 m behind the front. It sends them in once
  the fight has gone on 35 seconds, a fifth of the line is running, or the line is down to 60% of its
  size. After 30 quiet seconds it keeps a new reserve.
- **Regrouping.** An attack that fails, with almost a third of the line running and no reserve left,
  falls back together out of reach, around killing grounds, to a line 45 m behind its old front. It
  steadies there and goes in again together, at once if it's still being shot at there. It does this
  at most once every 50 seconds.
- **Sieges.** Once the army sees the enemy is behind walls or half walls, its tanks go first and drive
  straight through any wall ahead to make ways in for the infantry, and its suicide bombers run at the
  wall and blow holes in it. Outside a siege, a tank goes through a wall when the way around is much
  longer than straight there.
- **Shut out.** Troops with no way to the enemy and nothing to break in with wait 10 m back from the
  wall, and out of the reach of the enemy's guns as far as their side knows it. A side knows its enemy's
  guns reach as far as it has been hit from, around wherever it has seen the enemy or been fired on
  from. A shell tells it more: troops know a mortar round when one lands, and how far mortars reach.
- **Vehicles** keep pace with their infantry instead of driving ahead alone.
- **Marching blocks.** Loose foot soldiers far from the enemy fall into square blocks, facing the enemy,
  and blocks that broke up form again.
- **Routes** avoid places where the army has been dying, and crowded paths.

Each soldier also looks after itself:

- **Fear.** Near misses and blasts pin troops down: they move slower and shoot worse. Seeing friends die
  close by can break them. How scary something is depends on the odds around: a troop with many friends
  nearby and few enemies shrugs off a lot and calms down fast, and one that is outnumbered breaks
  sooner. In a dense crowd, each loss shakes each troop less. Troops behind sandbags or walls, troops
  guarding something, and blocks in good order scare less easily.
- **Running.** Broken troops stop shooting and run for ground that is both a long walk from the enemy
  and well out of its range, going around the enemy rather than past it. Out of a walled yard, that
  means back out the gap they came in by, not into the far corner. Once safe, they rally and return.
- **Cornered.** A broken troop with nowhere to run, or that gets nowhere for a second and a half, turns
  and fights at full accuracy for 8 seconds before it tries to run again.
- **Blocks hold together.** A marching block slows down when its troops are pinned, and doesn't lose
  single troops to fear: it breaks only once most of it is badly scared, and then everyone pinned or
  worse runs with the rest.
- **Wounded.** Badly hurt troops go back to a medic if their team has one.
- **Cover.** Pinned troops, and shooters stuck in the open, move behind sandbags or half walls nearby.
- **Pressing in, giving ground.** Shooters in the open who clearly outnumber the enemy around them
  push forward as they fire, half of them at a time while the rest cover them. Badly outnumbered ones
  back off slowly, still firing and keeping their target in range.
- **Suppression.** Machine guns keep firing for a few seconds where an enemy they lost sight of went
  to ground.
- **Picking targets.** Snipers leave armor alone and go for rocket soldiers, heavies, engineers, medics,
  flamethrowers, other snipers and Generals first. Mortars drop their shells where the enemy is packed,
  or on guns.
- **Repairs.** A tank or gun truck below 40% drives back to the nearest engineer within 150 m. It
  goes back to the fight once patched up to 80%.
- **Spacing.** Shooters in a firefight keep a little space from each other.
- **Range.** Snipers back away from enemies that get too close.
- **Melee.** Swordsmen and other melee fighters surround their target instead of queueing behind each
  other.
- **Steering.** Troops look ahead and step around others before they bump into them.

### General

The **General** steadies every friend within 30 m: they calm down much faster and are much harder to
pin or break. He stays about 35 m behind the front line, backs away from enemies that get close, and
up to six of the nearest soldiers stay around him as bodyguards. Medics see to him first. The enemy
goes for him above anyone else. His .50 pistol kills a soldier in one shot. When he dies, everyone
within 60 m of him is badly shaken, and for the next 25 seconds his whole side scares about twice as
easily and calms down at less than half the pace, fading as they get over it.

## Taking control

Following a Troop Carrier shows who's inside above that button. Follow a troop and press TAKE CONTROL at the bottom of the map to play as it. The battle starts or
resumes if it isn't running, at 1× speed. It has the same health, weapons and cooldowns as when it
fights by itself. Barracks and flags can't be played as.

| Input | Action |
|---|---|
| WASD, arrows | Move |
| Cursor | Aim |
| Space, or click | Attack. Hold to keep attacking |
| E, or right click (two-finger click) | Second ability |
| Q / F | Further abilities |
| Shift | Sprint: 1.6× speed, or Mach 2 for Flash |
| Pinch / mouse wheel / + − | Zoom |
| I, or the Immortal checkbox | Nothing can hurt it until you hand it back |
| P | Pause / resume |
| Esc, or RELEASE | Hand it back to itself, still following it |

Everything works from the keyboard and a trackpad: two-finger swipes do nothing while playing as a
troop, and aim locks on to an enemy close to where you point (red brackets). Shots hit whoever is in
their way and stop at walls.

| Troop | Attack | E | Q | F |
|---|---|---|---|---|
| Infantry, Heavy, Shotgunner, Rocket Soldier | Their gun | | | |
| Flamethrower | Flamethrower | | | |
| Troop Carrier | Let the troops out | | | |
| Sniper | Rifle | Scope on / off: look further toward the cursor | | |
| Railgunner, Super Railgunner | Railgun | | | |
| Swordsman | Sword | | | |
| Medic | Pistol | Hold: heal a friend within 6 m | | |
| General | .50 pistol: one shot kills a soldier | | | |
| Scout | Pistol | Binoculars on / off | | |
| Engineer | Pistol | Hold: repair | Hold: build sandbags | Hold: build a wall |
| Suicide Bomber | Detonate | | | |
| Tank | Cannon. The turret follows the cursor; it drives through walls | | | |
| MG Truck, MG Nest | Machine gun | | | |
| Mortar Truck, Mortar Nest | A shell on the spot you point at. The truck has to stand still | | | |
| Flash | Blitz: dash from enemy to enemy, punching | Lightning | Infinite mass punch | Flashtime on / off |
| Shardbearer | Shardblade, which also cuts walls | Lunge | | |
| Zeus | Thunderbolt | Storm | Thunderclap | Ride the lightning up to 120 m |

You can't walk through troops or vehicles, but you push them along, friend or enemy, and they push
whoever is behind them. Heavier ones move slower: soldiers can't budge a truck or a tank, while a tank
pushes anything. Nobody is pushed through a wall. Flash phases through everything, as he does by
himself.

**Flashtime** is Mach 2 from Flash's point of view. The battle runs at 3% speed while he moves, aims
and punches at a normal pace, and holding Space takes out whoever he passes. Holding Shift while
moving brings time back to normal for as long as he runs at Mach 2; letting go slows it again.

## Intel

Troops placed with **Intel** checked (the default) know where every enemy is and go after them.

Troops placed without it stay where they are until they see an enemy, come under fire or are told about one. Shots
landing within 4 m tell them where that team is, even from out of sight. Scouts
always start without intel and go looking. When one spots an enemy army, an exclamation mark in
that army's color appears over its head and it runs back to tell its own troops. Everyone within 12 m hears it, and troops who
know pass it on to others within 7 m, so the news spreads through a big army in seconds. Each troop
gets the exclamation mark when the news reaches it. They then
attack the team that was found, and only that team. If the scout dies on the way back, the news is lost.
Seeing an enemy scout doesn't reveal where its army is.

Scouts placed with **Realistic** checked (in the Scout's placement options) only report where they saw an
enemy army, not where it is now. They run back with it, and their army marches to that spot to look for
itself; troops the word hasn't reached yet keep doing what they were doing. Until a scout gets back, the
army goes by the last report it was given. Realistic scouts split up to look in different places. Once troops get there, that report is dropped, whatever they find: if the enemy has moved
on, they need another scout to find it. An army seen again more than 20 m
from where it was is news again. Without Realistic, a scout's news keeps its army up to date on where that
team is from then on.

Armies march on the enemy's troops, defenses and flags, never on its scouts. They shoot scouts that come
within range but don't chase them, unless the enemy has nothing but scouts left.

## Editing placed troops

**Edit** (T) selects troops already on the field: click one, or drag a box over several, and mines in
the box come too. The selected troops get a ring, and the window at the top left shows what you'd set
when placing them, as they are now: team, troop type, Intel, Defend, Realistic for scouts, the spawn
rate and limit for barracks, and how many a carrier takes. A box is partly ticked when only some of them
have it. Whatever you change applies to all of them, and a troop made into another type is made afresh
where it stands, at full health. Undo takes back a run of changes of one sort at a time. Edit works during
a battle too.

**Duplicate** (`) copies a troop on the field: click one and you're placing that type with all its
settings, its team included, and a barracks or carrier comes filled with what that one has.

## Presets

Place your troops and defenses, type a name under **Presets** in the left menu, and press **Save** (or Enter).
Click a saved preset to load that exact layout. Click × and then **Delete?** to remove one.
You can only save before a battle starts. If a battle is running, press Reset first.
Presets are stored in `~/Library/Application Support/WarX/presets/`.

## Troops

- **Infantry**: rifleman, medium range.
- **Sniper**: 120 m range and heavy hits. Slow to reload and fragile.
- **Railgunner**: a rifleman's range and health, with a railgun. Every slug that hits kills,
  whatever it hits: a tank, a hero, another railgunner. Slow to reload and hits about two shots in
  three; one Flash dodges still counts as a miss. Against a wall it does no more than a heavy
  round. Saves its shots for big targets when it has a choice. Each shot leaves a beam in the
  team's color: a white-hot core wound round by a double helix that uncoils and breaks into motes
  as it fades, with a shockwave at both ends and a spray of sparks where it lands. It sounds like
  a charge whine snapping into a crack and a deep boom, with the rails ringing after.
- **Swordsman**: armored, fast melee charger.
- **Heavy**: LMG gunner that fires 8-round bursts. Slow and armored.
- **Shotgunner**: closes in to fire a spread of 9 pellets, each hitting the first enemy in its way. Up close
  one blast kills; at its full 16 m it scatters over the crowd. Weak against armor.
- **Flamethrower**: walks up to 10 m and hoses the enemy with a jet of fire that burns everyone in the cone,
  through a crowd, and sets the ground alight. Burning ground hurts enemies who stand in it for a few seconds.
  Walls and trees stop the flames, and burn too. Strong against crowds and swordsmen; shotguns and heavies
  outgun it before it gets close.
- **Medic**: heals wounded allies from up to 6 m away, worst hurt first. It works a few metres behind
  the front line and backs off when enemies get through. Carries a weak pistol.
- **Scout**: runs around the map with binoculars that see 220 m, keeping clear of enemies. See
  [Intel](#intel). Enemies shoot a scout in range before anyone else, but don't chase it.
- **Rocket Soldier**: anti-armor rockets that wreck tanks and nests, but are poor against infantry.
  Picks armored targets first.
- **Engineer**: builds and repairs. It constantly weighs what's most useful: repairing a damaged
  tank or nest, walling off a mortar nest, sandbagging an MG nest, fixing damaged defenses,
  digging in early in the battle, or shooting back when an enemy gets close. Defending engineers keep
  everything within 36 m in repair and rebuild walls that were brought down.
- **Suicide Bomber**: wears a vest of explosives and sprints (7.5 m/s) at the thickest part of the enemy
  line, each picking a different clump. The blast hurts every enemy within 5.5 m and cracks walls, but spares
  their own side. If killed on the way, the bombs go off on the spot. If held up by a wall or a crowd
  within reach of the enemy, they blow up there.

### Vehicles

- **Tank**: heavily armored cannon. Shells explode on impact, hurting every enemy nearby and smashing defenses.
  With no way around a wall, it shells and grinds its way through.
  Drives over barbed wire and grinds through sandbags and walls.
- **MG Truck**: a pickup with a machine gun on the back. The fastest vehicle, at 11 m/s (40 km/h). It circles the enemy, firing as
  it goes, and parks to shoot when friends are in the way.
- **Mortar Truck**: a pickup with a mortar on the back, 9.5 m/s. Parks to lob shells over walls from up to 130 m, and
  drives off when anyone gets within 30 m, since it can't hit anything closer than 25 m.

- **Troop Carrier**: a covered truck with no gun, 10 m/s. It holds up to 10 troops, the driver included,
  and always belongs to a team. It's empty when placed: pick any troop on foot, specials included (not a
  vehicle or emplacement), and drop it on the carrier to load it with that troop. **Carries** in its
  placement options sets how many, and dropping a carrier on a carrier changes that. An empty carrier
  also fills up on the field: troops with a walk of 150 m or more to the enemy and a carrier within
  50 m on their way get in, up to 10, and it sets off once they're all in. In an army, they only get in
  if their walk is at least 60 m longer than the walk from where the carrier would let them out, so
  troops it has just let out don't climb back in. A carrier takes nobody where its side knows the
  enemy's fire reaches, nor for 45 seconds after letting a load out. It drives toward the enemy
  and stops to let everyone out the back 15 m before it would come within reach of the longest-ranged
  gun the enemy has (snipers and mortars aside), or 20 m behind the front of its own army, whichever
  comes first. Then it stays there, empty, for its side to use again. If it comes under fire before
  it gets there, it lets them out where it is. Nobody aims at an empty carrier
  (blasts still hurt it), and it doesn't keep its side in the battle. An enemy who gets into one takes
  it for their own side. Troops lost in a destroyed carrier count as losses.

Trucks have light armor, can't break through walls and are slowed by barbed wire. Engineers can repair them.

### Emplacements

- **MG Nest**: fixed, fortified machine gun that fires long bursts.
- **Mortar Nest**: fixed. Lobs shells over walls at long range, but can't hit anything closer than 28 m.
- **Barracks** (B): click to build an empty barracks. Then pick any troop and drop it inside, in any
  placement mode. The barracks takes that troop's type and team, and turns them out until
  it is destroyed (4000 HP). **Spawn every** is the seconds between them (1 by default, 5 is one every 5 seconds); **Limit** is how many of its
  own can be alive at once (unlimited by default), and it replaces losses. Both take any number. Placing a barracks on one
  that's already there changes both. Dropping a different troop in switches what it
  makes. An empty barracks makes nothing. Engineers repair barracks.
- **Flag** (L): bringing a flag down (2500 HP) doesn't destroy it: it goes back up at full health in the
  attackers' color. Troops placed with **Defend** checked defend the nearest flag of their color. Ones
  placed within 100 m of it hold their places; others go to it and scatter around it, farther out the
  more of them there are, and formations keep their shape. Defenders go after enemies who come within
  45 m of the flag or of their own spot, or who attack the flag, then return. If it's captured they go to the next nearest, or fight like everyone else until their color
  has a flag again. Barracks recruits defend if the troop dropped in had Defend checked. A team is still
  in the battle while it holds a flag. Defenders step up to a low
  wall to shoot over it, go around walls to meet anyone within a 45 m walk, and press in on enemy shooters
  as they fire. Once the enemy gets within 45 m of the flag, or up close to any of the guards, every
  defender goes for them, apart from a few who stay right by the flag. They don't follow anyone more
  than 100 m from the flag, and return to their posts afterwards.
- **Fort** (O): walls, wire and guns with a flag in the middle, for you to fill with troops. It is
  the same as building it by hand. The gate can face any of four ways. The blueprints are text files in `src/forts/`.
  - **Simple** (50 m across): half walls to shoot over, two machine guns behind the gate, and a
    breastwork that makes attackers cross the whole yard.
  - **Advanced** (130 m across): machine guns in the corner bastions sweep the walls. The gatehouse door
    is off to the side and the yard behind it is raked by guns firing through the main wall. The only way on is through a wired,
    zigzagging ward, around to an inner gate on the far side, then back again to the keep's door.
    Mortars stand in the closed-off east yard, which has room for barracks.

### Special

- **Flash**: a speedster based on the TV Barry Allen. Runs at Mach 2 (686 m/s) and throws
  super-speed punch flurries. Throws lightning at targets 25–120 m away, and uses the infinite
  mass punch to one-shot a tank or nest. Vibrates through walls, dodges 99.5% of incoming
  fire, and heals 20 HP/s. Only another speedster can't be dodged. His lightning is his team's
  color. Every punch also hits up to two more enemies within reach. A few hundred riflemen
  can't bring him down, but a big enough army can.
- **Shardbearer**: a knight in powered plate, inspired by the Stormlight Archive.
  - **The plate:** charged plate is weightless to its wearer and boosts strength and speed. He
    sprints at 8.5 m/s, tramples barbed wire, and lunges 4–18 m to arrive swinging. The plate
    turns 97% of bullet damage and stops ordinary blades outright. Glowing
    cracks spread across it as it takes damage.
  - **The blade:** it passes through living bodies without a wound and severs the soul. Any
    clean hit kills a person outright, however armored, and the eyes burn out in dark smoke. Each swing can hit up to 4 people. Steel and stone simply part: vehicles
    and emplacements take 600 damage per swing, and walls are cut straight through.
  - **Weaknesses:** heavy, repeated impacts crack plate. Rockets and tank shells are his
    counter, and so is a big enough rifle line.
- **Zeus**: the god of thunder, striding on a storm cloud.
  - **Thunderbolts:** thrown up to 95 m, they explode on impact and then jump to up to 6 more enemies.
  - **Storms:** every 13 seconds he can call one down on a thick crowd, and lightning strikes it for 5 seconds.
  - **Thunderclap:** three or more enemies within 4 m get hurled back.
  - **Riding the lightning:** with nobody around, he crosses the map up to 120 m at a time. Walls stop him on
    foot, so when there's no short way around he rides over them.
  - **Weaknesses:** 5000 HP, armor and fast healing still give way to a couple of hundred rocket
    soldiers, or a much bigger rifle army.
    Lightning only heals him, and a Shardblade wounds him without taking his soul.
- **Super Railgunner**: a steel war robot carrying the Railgunner's railgun, with three times a
  tank's health (6600 HP). Rifles, rockets and shells take a long time to wear him down. A single
  railgun slug still kills him.

All specials are click-only, with no hotkey.

Ranged troops placed right behind sandbags dig in and hold that position, letting the enemy come to them.
If no enemy shows up for 25 seconds, they leave cover and advance.

## Terrain

The map starts blank. **Terrain Editor**, under Map in the left menu just above Presets, makes new land:

- **Size**: the battlefield, a square from 64 m to 10 km across. Up to 1024 m it sits in the middle
  of the 1024 m map; a bigger one is the map. Everything outside it is off limits, and troops never
  go there. The land carries on past it, a little dimmer, as far as you can see. You can zoom out
  further on a bigger map, far enough to see all of it. A 10 km map takes a few seconds to make and
  about a gigabyte of memory.
- **Forests**: how much of the land is forest. Troops walk between the trees but can't see or shoot
  through them. Tanks and explosions knock trees down.
- **Rivers**: deep water no one can cross, from one side of the battlefield to the other, with
  **Bridges** and **Fords** (shallow water, slow to wade) on each. A river with neither divides the field.
- **Lakes**, and a **Seed**: the same settings and seed always make the same land. **Random** picks a new seed.

The picture beside the settings shows the land they make. **Generate** puts it on the map, **Blank**
clears it back to open ground, and **Cancel** (or Esc) closes the window. A new map, blank or not, clears everything on it, and Undo brings the
old map back with all of it. Clear keeps the land and removes the rest, and presets save it.

## Defenses

- **Wall**: blocks movement and bullets. Takes thousands of rifle rounds to bring down; explosions,
  tanks and Shardbearers break it much faster.
- **Half wall**: chest-high concrete. Like sandbags, it blocks movement and troops can shoot over it,
  but it is nearly as tough as a full wall. Use it to build a fort that holds.
- **Sandbags**: block movement and give cover, and troops can shoot over them. Gunfire wears them down.
- **Barbed wire**: slows troops to a crawl.
- **Land Mine**: click to lay one, or drag to lay a row of them 4 m apart. A mine belongs to the team that
  was selected and goes off under the first enemy to step or drive on it, hurting everyone within 4 m and
  crippling a vehicle on top. Friends walk over their own mines. The eraser picks them up, and Edit can
  hand them to another team.

Troops that are fully walled off wait 10 m back from the wall, out of the enemy's fire as far as they
know it. They never break out on their own, but tanks and Shardbearers go through the wall, and in a
siege suicide bombers blow holes in it.

## Dev tools

```sh
cargo run --release -- --bench 25000          # headless sim benchmark (4 teams x 25k)
cargo run --release -- --shot out.png --scenario demo --seconds 30 --paused 1
cargo run --release -- --shot out.png --bench-draw 40          # time drawing a frame, and each part of it
cargo run --release -- --shot out.png --scenario demo --control 1 --aim 30,0 --press 0 --for 2     # play as a Sniper
cargo run --release -- --shot out.png --scenario terrain --seed 7 --size 760 --fit 1 --editor 1   # generated land, editor open
cargo run --release -- --shot out.png --scenario empty --preset "Red Fort" --attack 1 --seconds 45 --intel 1 --team 1   # Blue assaults a saved layout, seen with Y
cargo run --release -- --export-sounds sounds/                # write every sound as a WAV
cargo test --release lab_report -- --ignored --nocapture      # play the AI's test battles and report what held troops still
```

The test battles live in `src/sim/lab.rs`. The report counts, for each battle, the seconds troops spent
standing still while being hit and standing against a wall, what held them, and how the battle went.
`LAB=name` runs only the battles whose name has that in it, `LAB_WHY=s` prints troops standing still
from `s` seconds in, `LAB_BLOCKS=kind` prints that kind's blocks every 5 seconds, and
`LAB_MAP=x0,y0,x1,y1,t1,t2` prints that part of the map at those times.

## Layout

- `src/sim/`: simulation. Uses rayon for multithreading, spatial grids, and per-team flow fields.
  `terrain.rs` makes the land, `carrier.rs` drives troop carriers, `hazards.rs` has fire and mines,
  `command.rs` is each side's commander, `squads.rs` moves marching blocks, `lab.rs` has test battles.
- `src/render/`: wgpu renderer and WGSL shaders. Covers terrain, decals, troops, effects and bloom.
- `src/ui.rs`: egui interface.
- `src/game.rs`: tools, battle phases, input handling.
- `src/audio.rs`: procedural gunfire, deaths and battle ambience, and recorded swords and shotguns (cpal).
- `src/presets.rs`: saving and loading layouts.
- `TODO.txt`: ideas for later.

## Credits

Sword sounds by [StarNinjas](https://opengameart.org/content/20-sword-sound-effects-attacks-and-clashes) (CC0).\
Shotgun blasts from [The Free Firearm Sound Library](https://opengameart.org/content/the-free-firearm-sound-library) (CC0).
