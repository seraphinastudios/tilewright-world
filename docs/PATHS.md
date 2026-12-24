# Paths

A search for the way of a round body from one place to another, in two
languages that give the same path:

| Where | What |
| --- | --- |
| Go, for servers | [`go/nav`](../go/nav), `github.com/seraphinastudios/tilewright-world/go/nav` |
| JavaScript with TypeScript types, for browsers | `@seraphinastudios/tilewright-pack/nav`, a module of its own without WebAssembly |
| Shared cases | [`fixtures/nav`](../fixtures/nav/README.md) |

It belongs to the movement rule of [WALKING.md](WALKING.md): the same body and
the same answers about what blocks. **Every path it returns has been walked** by
that rule before it is returned, from the start to the end.

It is for short ways on one level of one plane, up to a few chunks. Stairs and
portals, trips across a world, and crowds are not part of it. Like the movement
rule it is no part of the world format or the pack.

## Use it

```go
finder, err := nav.New(walk.Body{Radius: 0.3, Speed: 0.34, MaxClimb: 12})
path, err := finder.Find(ctx, ground, nav.Query{From: at, To: goal}, scratch)

// Each step, until next is len(path.Points):
dx, dy, next = finder.Steer(path.Points, next, at)
at, touched = walker.Step(ground, at, dx, dy)
```

```js
import { Finder } from "@seraphinastudios/tilewright-pack/nav";

const finder = new Finder({ radius: 0.3, speed: 0.34, maxClimb: 12 });
const path = finder.find(ground, { from: at, to: goal, limit: 8000 });

const way = finder.steer(path.points, next, at);
at = walker.step(ground, at, way.x, way.y);
next = way.next;
```

**The ground** is the one `walk` takes. Tiles that the game does not know, such
as those of chunks that have not arrived, are solid. A server whose doors change
gives each search a ground that answers from a copy of their state.

**The answer** says where the path leads:

| Outcome | Meaning |
| --- | --- |
| Reached | To the goal |
| Nearest | There is no way to the goal, or no body can be there, as in a wall. The path leads to the nearest place that can be reached. Also if the steps of the body would carry it past the goal and down a ledge: then the path ends within a step of the goal |
| Limited | The search met its limit before it found the goal. The path leads to the nearest place found until then |

**Unwelcome tiles.** `Extra` says for each tile, in hundredths, how much longer
a way through it counts: with 100, twice as long. For roads that are better than
the rest, give the rest something.

**The limit** bounds every search. It counts places looked at, of which a tile has
12 or so, and separately steps tried out; neither gets above it. A few tiles
around the start and the goal are looked at in any case. Memory grows with
the places looked at, not with what the ground or the goal says. A goal out of
reach is what costs most, because everything within reach is looked at.

**Many at once.** In Go a `Finder` never changes and serves any number of
goroutines. Give each its own `Scratch`, which keeps memory from search to
search. When the context ends, `Find` returns its error.

**Steering.** Every step of the movement rule is equally long, so a body cannot
stop at a given point. `Steer` goes on to the next point once the body is within
half a step, and the path ends that near to its last point. Its directions are
whole numbers from -127 to 127, so they can be sent as signed bytes and the
receiver walks the very steps that were tried out. That holds for a body that
starts where the search started, on ground that has not changed. Otherwise the
body follows the path as well as it can, and the caller asks again if it no longer
gets on.

| Input | Bounds |
| --- | --- |
| Radius and highest climb of the body | Those of `walk` |
| Speed | 1/64 to 1 tile per step |
| Distance of the goal along x and along y | At most 1024 tiles |
| Limit | 1 to 131072, 20000 without one |

## How it searches

1. **Straight ahead.** If nothing is in the way and no tile is unwelcome, that is
   the path.
2. **Openings.** Each tile is cut into four quarters. What blocks a body in a
   quarter (a wall, high ground or a round thing, each grown by the body's
   radius) reaches into it over one of its corners. So each side of a quarter has
   at most one opening, and whether two openings are connected depends only on
   which corners' blocked parts touch. Both are worked out in whole numbers from
   the shapes themselves, so a gap is found however narrow it is.
3. **The search** is A* from opening to opening, through their middles.
4. **Straightening** takes out points that are not needed and draws the others
   tight around the corners. The line between two points may pass something up to
   1/64 of a tile nearer than the body's radius; the body slides round it.
5. **Trying out.** The movement rule walks the path as `Steer` leads it. Should it
   not get through, the search goes on without the opening where it stopped.

**Height.** A drop may be of any size, and high ground blocks, so a ledge is
one-way. A body that has just stepped down is still partly on the high ground and
may step back, or over the corner of a pit onto the next high tile, as the
movement rule lets it.

**A start inside something**, because a door closed, is left by the nearest way
straight out, up to two tiles long, that the movement rule allows.

**A goal at the foot of high ground**, nearer than the body's radius, can only be
got to by who comes down there. Once the search has got to the ground beside it,
it looks for a way over the top for about as long again, and then leads to the
nearest place.

**Length.** On generated ground of 16 by 16 tiles, 9 of 10 paths were within 1 % of
the shortest way on a grid of 1/16 tile, and the longest was 4 % longer.

## What it does not find

- A path is close to the shortest, but not always the shortest.
- "Nearest" is exact to about 1/8 of a tile where the goal is near, and to about
  1 % of the distance where it is far.
- Over the corner of a pit there is only a place as wide as the body's radius to
  step across. A body whose steps are longer than that may miss it, and then the
  search does not use it.
- The movement rule rounds to whole units. A body that passes a corner at exactly
  its radius can sometimes slip by where, by the shapes, there is no way. The
  search does not look for that.

- A way out for a start inside something is only looked for straight ahead, in 16
  directions. A body that must turn to get out, such as a wide one in a narrow
  door, may stay where it is.
- A goal at the foot of high ground may be called out of reach though there is a
  long way round to the top.

## The same on every processor

Costs and shapes are whole numbers. The few fractions follow the rules of
[WALKING.md](WALKING.md), and the order in which places are looked at never depends
on the machine, the memory used before, or the language. Validation runs the
cases in both languages on x86-64 Linux and on an ARM Mac.

## Time

On a Ryzen 9 9950X3D with other programs running, for the example body on a field of
64 by 32 tiles, which is two chunks, between places more than 40 tiles apart:

| | Places looked at | Go | Node 22, median |
| --- | --- | --- | --- |
| Nothing in the way | 0 | 0.06 ms | 0.1 ms |
| Among walls and trees | 1750 | 0.6 ms | 1.1 ms |
| On uneven ground | 2470 | 1.1 ms | 2.7 ms |
| Back and forth through a maze | 12900 | 3.3 ms | 8.5 ms |
| No way, so all of one chunk is searched | 7700 | 2.3 ms | 4.6 ms |
| Among walls and trees, 28 goroutines at once | 1750 | 0.06 ms each | |

`go test ./nav -run '^$' -bench Find` measures the Go side. A browser on a slower
computer needs several times as long. For a click that must not cost a frame, set a
limit: 8000 places are enough for most ways over two chunks.
