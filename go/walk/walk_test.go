// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package walk

import (
	"go/ast"
	"go/importer"
	"go/parser"
	"go/token"
	"go/types"
	"math"
	"slices"
	"testing"
)

// clearance is how far a body of the given radius is from what blocks it,
// worked out apart from the rule. Negative means that it reaches into
// something. Solid tiles and round things count, not high ground.
func clearance(ground Ground, at Position, radius int32) float64 {
	x, y := float64(at.X)/UnitsPerTile, float64(at.Y)/UnitsPerTile
	nearest := math.Inf(1)
	for ty := math.Floor(y) - 2; ty <= math.Floor(y)+2; ty++ {
		for tx := math.Floor(x) - 2; tx <= math.Floor(x)+2; tx++ {
			tile := ground.WalkTile(int64(tx), int64(ty))
			if tile.Solid {
				nearest = min(nearest, math.Hypot(
					x-min(max(x, tx), tx+1), y-min(max(y, ty), ty+1)))
			}
			if tile.Radius > 0 {
				nearest = min(nearest, math.Hypot(x-tx-0.5, y-ty-0.5)-float64(tile.Radius)/UnitsPerTile)
			}
		}
	}
	return nearest - float64(radius)/UnitsPerTile
}

const hair = 1e-9

func TestNeverReachesIntoAnything(t *testing.T) {
	file := readCases(t)
	for _, r := range file.Random {
		walker := file.walker(t, r.Body)
		radius := Units(file.Bodies[r.Body].Radius)
		clear := 0
		r.walk(walker, func(i int, from, to Position, _, _ int32, _ []TileXY) {
			before := clearance(r, from, radius)
			after := clearance(r, to, radius)
			if before >= -hair {
				clear++
				if after < -hair {
					t.Fatalf("%s: step %d from %v to %v reaches %v into something", r.Name, i, from, to, -after)
				}
			}
			if want := r.WalkTile(to.Tile().X, to.Tile().Y).Height; to.Z != want {
				t.Fatalf("%s: step %d: z is %d on ground of height %d", r.Name, i, to.Z, want)
			}
		})
		if clear < r.Steps/2 {
			t.Errorf("%s: only %d of %d steps began clear of everything", r.Name, clear, r.Steps)
		}
	}
}

// Wherever a body that began clear of everything has walked, it can go on in
// some direction. (One that began inside a wall may come out where there is
// no room to go on.)
func TestNeverStuck(t *testing.T) {
	file := readCases(t)
	for _, r := range file.Random {
		walker := file.walker(t, r.Body)
		radius := Units(file.Bodies[r.Body].Radius)
		began, stopped := false, 0
		r.walk(walker, func(i int, from, to Position, _, _ int32, _ []TileXY) {
			if i%500 == 0 {
				began = clearance(r, from, radius) > 0
			}
			if !began || from.X != to.X || from.Y != to.Y {
				return
			}
			stopped++
			for angle := 0.0; angle < 2*math.Pi; angle += math.Pi / 16 {
				next, _ := walker.Step(r, to, int32(127*math.Cos(angle)), int32(127*math.Sin(angle)))
				if next.X != to.X || next.Y != to.Y {
					return
				}
			}
			t.Fatalf("%s: step %d: stuck at %v", r.Name, i, to)
		})
		if stopped < 100 {
			t.Errorf("%s: only %d steps ended where they began", r.Name, stopped)
		}
	}
}

func TestHighGroundIsAWallOnceLeft(t *testing.T) {
	file := readCases(t)
	r := file.Random[1]
	body := file.Bodies[r.Body]
	walker, radius := file.walker(t, r.Body), Units(body.Radius)
	// The clearance from ground too high for a body at the given height.
	high := func(at Position, height int32) float64 {
		return clearance(groundFunc(func(x, y int64) Tile {
			return Tile{Solid: int64(r.WalkTile(x, y).Height)-int64(height) > int64(body.MaxClimb)}
		}), at, radius)
	}
	down, blocked := 0, 0
	r.walk(walker, func(i int, from, to Position, _, _ int32, _ []TileXY) {
		height := r.WalkTile(from.Tile().X, from.Tile().Y).Height
		if high(from, height) < -hair {
			down++
			return
		}
		if from.Tile() == to.Tile() {
			if high(to, height) < -hair {
				t.Fatalf("step %d from %v to %v reaches into high ground", i, from, to)
			}
			blocked++
		}
	})
	if down < 100 || blocked < 1000 {
		t.Errorf("only %d steps began at a ledge and %d clear of one", down, blocked)
	}
}

func TestStaysInAClosedRoom(t *testing.T) {
	// Walls one tile thick that only meet at corners, and trees.
	rows := []string{
		".........",
		"...##....",
		"..#..#...",
		".#.T..#..",
		"..#...#..",
		"...#.#...",
		"....#....",
	}
	ground := groundFunc(func(x, y int64) Tile {
		if y < 0 || y >= int64(len(rows)) || x < 0 || x >= int64(len(rows[0])) {
			return Tile{}
		}
		switch rows[y][x] {
		case '#':
			return Tile{Solid: true}
		case 'T':
			return Tile{Radius: 358}
		}
		return Tile{}
	})
	for _, body := range []Body{
		{Radius: 0.3, Speed: 0.34}, {Radius: 0.3, Speed: 1.7}, {Radius: 0.3, Speed: MaxSpeed},
		{Radius: MinBodyRadius, Speed: 0.34}, {Radius: MinBodyRadius, Speed: 3}, {Radius: MinBodyRadius, Speed: MaxSpeed},
	} {
		walker, err := New(body)
		if err != nil {
			t.Fatal(err)
		}
		random := xorshift(7)
		at := Position{X: 4*1024 + 512, Y: 3*1024 + 512}
		for i := range 50000 {
			next, _ := walker.Step(ground, at, int32(random.next()%255)-127, int32(random.next()%255)-127)
			if tile := next.Tile(); tile.X < 2 || tile.X > 5 || tile.Y < 2 || tile.Y > 5 || ground(tile.X, tile.Y).Solid {
				t.Fatalf("%+v: step %d from %v left the room at %v", body, i, at, next)
			}
			at = next
		}
	}
}

// A body held against things either gets on or rests. It never comes back to
// where it was, which would look like trembling.
func TestHoldingADirectionComesToRest(t *testing.T) {
	file := readCases(t)
	walks := append(slices.Clone(file.Random[:3]),
		randomWalk{Name: "things of every size", Body: "person", Seed: 9, Solid: 15, Things: 25, Levels: 1},
		randomWalk{Name: "things of every size on uneven ground", Body: "person", Seed: 10, Solid: 10, Things: 25, Levels: 2, LevelHeight: 10})
	for _, r := range walks {
		walker := file.walker(t, r.Body)
		random := xorshift(r.Seed)
		rests := 0
		for i := range 6000 {
			at := Position{X: int64(random.next() % 262144), Y: int64(random.next() % 262144)}
			// The eight directions of a keyboard, and any others.
			dx, dy := int32(random.next()%3)-1, int32(random.next()%3)-1
			if i%4 == 0 {
				dx, dy = int32(random.next()%255)-127, int32(random.next()%255)-127
			}
			for range 150 {
				at, _ = walker.Step(r, at, dx, dy)
			}
			seen := []Position{at}
			for range 20 {
				next, _ := walker.Step(r, at, dx, dy)
				if next == at {
					rests++
					break
				}
				if slices.Contains(seen, next) {
					t.Fatalf("%s: comes back to %v in direction %d,%d", r.Name, next, dx, dy)
				}
				seen = append(seen, next)
				at = next
			}
		}
		if rests < 1000 {
			t.Errorf("%s: only %d walks came to rest", r.Name, rests)
		}
	}
}

func TestSameEverywhereOnThePlane(t *testing.T) {
	r := readCases(t).Random[1]
	walker, err := New(Body{Radius: 0.3, Speed: 0.34, MaxClimb: 12})
	if err != nil {
		t.Fatal(err)
	}
	const shiftX, shiftY = -(1 << 31), 1<<31 - 100
	shifted := groundFunc(func(x, y int64) Tile { return r.WalkTile(x-shiftX, y-shiftY) })
	r.Steps = 20000
	r.walk(walker, func(i int, from, to Position, dx, dy int32, touched []TileXY) {
		from.X += shiftX * UnitsPerTile
		from.Y += shiftY * UnitsPerTile
		got, gotTouched := walker.Step(shifted, from, dx, dy)
		to.X += shiftX * UnitsPerTile
		to.Y += shiftY * UnitsPerTile
		if got != to || len(gotTouched) != len(touched) {
			t.Fatalf("step %d: %v, not %v", i, got, to)
		}
	})
}

func TestFreeStepsAreEquallyLong(t *testing.T) {
	walker, err := New(Body{Radius: 0.3, Speed: 0.34})
	if err != nil {
		t.Fatal(err)
	}
	open := groundFunc(func(int64, int64) Tile { return Tile{} })
	for dx := int32(-127); dx <= 127; dx++ {
		for dy := int32(-127); dy <= 127; dy++ {
			if dx == 0 && dy == 0 {
				continue
			}
			to, touched := walker.Step(open, Position{X: 500, Y: -500}, dx, dy)
			length := math.Hypot(float64(to.X-500), float64(to.Y+500))
			if math.Abs(length-0.34*UnitsPerTile) > 0.71 || touched != nil {
				t.Fatalf("direction %d,%d: %v units, touched %v", dx, dy, length, touched)
			}
		}
	}
}

func TestADoorIsTouchedAndThenOpens(t *testing.T) {
	door, open := TileXY{X: 2, Y: 0}, false
	ground := groundFunc(func(x, y int64) Tile {
		return Tile{Solid: y != 0 || !open && (TileXY{x, y}) == door}
	})
	walker, err := New(Body{Radius: 0.3, Speed: 0.34})
	if err != nil {
		t.Fatal(err)
	}
	at := Position{X: 512, Y: 512}
	for range 20 {
		var touched []TileXY
		at, touched = walker.Step(ground, at, 1, 0)
		if slices.Contains(touched, door) {
			if open {
				t.Fatal("an open door was touched")
			}
			if at.X != 2*UnitsPerTile-307 {
				t.Fatalf("stopped at %d", at.X)
			}
			open = true
		}
	}
	if !open || at.Tile().X <= door.X {
		t.Fatalf("ended at %v, door open: %v", at, open)
	}
}

func TestNewChecksBodies(t *testing.T) {
	for _, body := range []Body{
		{}, {Radius: 0.3}, {Speed: 1}, {Radius: 0.3, Speed: -1}, {Radius: 0.3, Speed: 8.001},
		{Radius: 0.91, Speed: 1}, {Radius: 0.0624, Speed: 1},
		{Radius: math.NaN(), Speed: 1}, {Radius: 0.3, Speed: math.NaN()}, {Radius: 0.3, Speed: math.Inf(1)},
	} {
		if _, err := New(body); err == nil {
			t.Errorf("%+v was accepted", body)
		}
	}
}

// Go may join a product and a sum into one operation that rounds once, and
// does so on ARM. JavaScript never does. Converting the product prevents it,
// so every product of floats in the package has to be converted by itself.
func TestProductsAreRoundedByThemselves(t *testing.T) {
	files := token.NewFileSet()
	var parsed []*ast.File
	for _, name := range []string{"doc.go", "walk.go"} {
		file, err := parser.ParseFile(files, name, nil, 0)
		if err != nil {
			t.Fatal(err)
		}
		parsed = append(parsed, file)
	}
	info := types.Info{Types: map[ast.Expr]types.TypeAndValue{}}
	config := types.Config{Importer: importer.ForCompiler(files, "source", nil)}
	if _, err := config.Check("walk", files, parsed, &info); err != nil {
		t.Fatal(err)
	}
	isFloat := func(expression ast.Expr) bool {
		of := info.Types[expression]
		basic, ok := of.Type.Underlying().(*types.Basic)
		return ok && of.Value == nil && basic.Info()&types.IsFloat != 0
	}
	converted := map[ast.Expr]bool{}
	products := 0
	for _, file := range parsed {
		ast.Inspect(file, func(node ast.Node) bool {
			switch node := node.(type) {
			case *ast.CallExpr:
				if name, ok := node.Fun.(*ast.Ident); ok && name.Name == "float64" {
					converted[node.Args[0]] = true
				}
			case *ast.BinaryExpr:
				if node.Op == token.MUL && isFloat(node) {
					products++
					if !converted[node] {
						t.Errorf("%s: write float64(a * b)", files.Position(node.Pos()))
					}
				}
			case *ast.AssignStmt:
				if node.Tok == token.MUL_ASSIGN && isFloat(node.Lhs[0]) {
					t.Errorf("%s: write a = float64(a * b)", files.Position(node.Pos()))
				}
			}
			return true
		})
	}
	if products < 8 {
		t.Errorf("found only %d products", products)
	}
}

func BenchmarkStep(b *testing.B) {
	file := readCases(b)
	open := randomWalk{Seed: 1, Levels: 1}
	for _, bench := range []struct {
		name string
		walk randomWalk
	}{{"open ground", open}, {"among walls and trees", file.Random[0]}, {"in the thick of it", file.Random[2]}} {
		b.Run(bench.name, func(b *testing.B) {
			walker := file.walker(b, "person")
			b.ReportAllocs()
			bench.walk.Steps = b.N
			bench.walk.walk(walker, func(int, Position, Position, int32, int32, []TileXY) {})
		})
	}
}
