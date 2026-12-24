// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package twpiece_test

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"maps"
	"os"
	"path/filepath"
	"reflect"
	"slices"
	"strings"
	"testing"

	"github.com/seraphinastudios/tilewright-world/go/twpack"
	"github.com/seraphinastudios/tilewright-world/go/twpiece"
)

const fixtures = "../../fixtures/pieces"

func document(t *testing.T) string {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(fixtures, "rules.json"))
	if err != nil {
		t.Fatal(err)
	}
	return string(data)
}

func parse(t *testing.T, document string) *twpiece.Rules {
	t.Helper()
	rules, err := twpiece.ParseRules([]byte(document))
	if err != nil {
		t.Fatal(err)
	}
	return rules
}

func cut(t *testing.T, world string, rules *twpiece.Rules) (*twpiece.World, error) {
	t.Helper()
	pack, err := twpack.Open(t.Context(), filepath.Join(fixtures, world+".twpack"), twpack.Limits{})
	if err != nil {
		t.Fatal(err)
	}
	defer pack.Close()
	return twpiece.Cut(t.Context(), pack, rules)
}

func mustCut(t *testing.T, world string) *twpiece.World {
	t.Helper()
	w, err := cut(t, world, parse(t, document(t)))
	if err != nil {
		t.Fatal(err)
	}
	return w
}

func decode(t *testing.T, w *twpiece.World, name twpiece.Name) *twpiece.Piece {
	t.Helper()
	p, err := twpiece.Decode(w.Data(name))
	if err != nil {
		t.Fatal(err)
	}
	return p
}

// The world without secrets has ordinary walls where the other has
// passages, and nothing behind them. If any ordinary piece differed, it
// would tell a player which of the two they are in.
func TestOrdinaryPiecesHideSecrets(t *testing.T) {
	secrets, plain := mustCut(t, "secrets"), mustCut(t, "plain")
	if !slices.Equal(secrets.Pieces, plain.Pieces) {
		t.Errorf("ordinary pieces differ:\n%v\n%v", secrets.Pieces, plain.Pieces)
	}
	if len(secrets.Pieces) != 4 {
		t.Errorf("%d ordinary pieces, want one for each chunk of the town, and one for the ledge", len(secrets.Pieces))
	}
	if len(plain.Rooms) != 0 || plain.Report.Passages != 0 {
		t.Errorf("the plain world has rooms %v and %d passages", plain.Rooms, plain.Report.Passages)
	}
	// No word of a secret is in the bytes of an ordinary piece.
	for _, placed := range secrets.Pieces {
		for _, word := range []string{"secret", "false", "trap", "spikes", "chest", "brass", "vault", "calm", "Caves"} {
			if bytes.Contains(secrets.Data(placed.Name), []byte(word)) {
				t.Errorf("piece %v holds the word %q", placed, word)
			}
		}
	}
}

func TestRoomsOfFixture(t *testing.T) {
	w := mustCut(t, "secrets")
	type summary struct {
		first  twpiece.Tile
		tiles  int
		open   bool
		pieces int
	}
	var got []summary
	for _, room := range w.Rooms {
		got = append(got, summary{room.First, room.Tiles, room.Open, len(room.Pieces)})
	}
	want := []summary{
		{twpiece.Tile{Plane: "town", Layer: -1, X: 16, Y: 3}, 12, false, 1},
		{twpiece.Tile{Plane: "town", Layer: -1, X: 10, Y: 7}, 1, true, 1},
		{twpiece.Tile{Plane: "town", Layer: 0, X: 10, Y: 2}, 20, false, 1},
		{twpiece.Tile{Plane: "town", Layer: 0, X: 27, Y: 15}, 2, false, 1},
		{twpiece.Tile{Plane: "vault", Layer: 0, X: 0, Y: 0}, 12, false, 1},
	}
	if !reflect.DeepEqual(got, want) {
		t.Errorf("rooms\n%v\nwant\n%v", got, want)
	}
	if room, ok := w.RoomAt(twpiece.Tile{Plane: "vault", X: 2, Y: 2}); !ok || room != 4 {
		t.Errorf("RoomAt the vault is %d, %v", room, ok)
	}
	for _, tile := range []twpiece.Tile{
		{Plane: "town", X: 0, Y: 0}, {Plane: "town", X: 9, Y: 3}, {Plane: "town", X: -4000, Y: 0}, {Plane: "nowhere"},
	} {
		if room, ok := w.RoomAt(tile); ok {
			t.Errorf("RoomAt %v is %d", tile, room)
		}
	}
	if got, want := w.Report.BlockedExits, []twpiece.Tile{{Plane: "town", X: 31, Y: 13}, {Plane: "town", Layer: 1, X: 32, Y: 13}}; !slices.Equal(got, want) {
		t.Errorf("blocked exits %v, want %v", got, want)
	}
	if len(w.Report.Telltales)+len(w.Report.UnusedFields)+len(w.Report.Holes) != 0 {
		t.Errorf("unexpected findings: %+v", w.Report)
	}
	if got, want := w.Report.Kinds["treasure"], (twpiece.Count{All: 2}); got != want {
		t.Errorf("treasure %v, want %v", got, want)
	}
}

func at(p *twpiece.Piece, x, y int) (ground []twpiece.Look, things []twpiece.Look) {
	tile := y*int(p.ChunkSize) + x
	for _, grid := range p.Ground {
		if grid[tile] != 0 {
			ground = append(ground, p.Looks[grid[tile]-1])
		}
	}
	for _, thing := range p.Things {
		if int(thing.Tile) == tile {
			things = append(things, p.Looks[thing.Look])
		}
	}
	return ground, things
}

func TestPieceContent(t *testing.T) {
	w := mustCut(t, "secrets")
	piece := func(layer int32) *twpiece.Piece {
		for _, placed := range w.Pieces {
			if placed.Layer == layer {
				return decode(t, w, placed.Name)
			}
		}
		t.Fatalf("no piece on layer %d", layer)
		return nil
	}
	street, cave := piece(0), piece(-1)
	fields := func(pairs ...any) map[string]twpiece.Value {
		out := map[string]twpiece.Value{}
		for i := 0; i < len(pairs); i += 2 {
			out[pairs[i].(string)] = pairs[i+1]
		}
		return out
	}
	wall := twpiece.Look{Layer: "wall", Body: twpiece.BodySquare, Opaque: true, Fields: fields("face", "wall")}
	tests := []struct {
		name   string
		piece  *twpiece.Piece
		x, y   int
		things []twpiece.Look
	}{
		{"a wall", street, 2, 1, []twpiece.Look{wall}},
		{"a passage", street, 9, 3, []twpiece.Look{wall}},
		{"a door, with a field of its own and without its key", street, 6, 6, []twpiece.Look{
			{Tag: "door", Layer: "wall", Body: twpiece.BodySquare, Opaque: true, Fields: fields("face", "door", "light.strength", int64(1))}}},
		{"a gate, which one sees through", street, 20, 6, []twpiece.Look{
			{Tag: "door", Layer: "wall", Body: twpiece.BodySquare, Fields: fields("face", "gate")}}},
		{"a tree", street, 27, 3, []twpiece.Look{
			{Layer: "item", Body: twpiece.BodyRound, Fields: fields("face", "tree", "sway.degrees", 2.5, "sway.seconds", int64(3))}}},
		{"a lantern, with fields of each type of its own", street, 30, 5, []twpiece.Look{
			{Layer: "item", Opaque: true, Fields: fields("face", "lantern", "frames", int64(2), "seconds", 1.5,
				"light.strength", int64(6), "light.color", "ffd080")}}},
		{"a bed on a sub-layer", street, 4, 4, []twpiece.Look{{Layer: "item", SubLayer: -1, Fields: fields("face", "bed")}}},
		{"a hidden trapdoor", street, 3, 12, nil},
		{"the step of a stairwell", street, 21, 11, []twpiece.Look{{Layer: "item", OwnLayerOnly: true, Fields: fields("face", "steps")}}},
		{"a ladder without the trap on it", cave, 14, 10, []twpiece.Look{{Layer: "item", Fields: fields("face", "ladder")}}},
		{"solid rock", cave, 0, 0, nil},
		{"a lamp in a hidden room", cave, 18, 4, nil},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if _, got := at(test.piece, test.x, test.y); !reflect.DeepEqual(got, test.things) {
				t.Errorf("got  %+v\nwant %+v", got, test.things)
			}
		})
	}
	if ground, _ := at(cave, 9, 4); len(ground) != 1 || ground[0].Body != twpiece.BodySquare ||
		!reflect.DeepEqual(ground[0].Fields, fields("face", "water", "frames", int64(4), "seconds", 0.25)) {
		t.Errorf("water is %+v", ground)
	}
	if ground, _ := at(cave, 18, 4); ground != nil {
		t.Errorf("a hidden room's ground is in the ordinary piece: %+v", ground)
	}
	if got := street.Heights[20*32]; got != 0 {
		t.Errorf("the height of an empty tile is %d", got)
	}
	if got := street.Heights[15*32]; got != 3 {
		t.Errorf("height %d, want 3", got)
	}
	if got := cave.Zones; !reflect.DeepEqual(got, []map[string]twpiece.Value{fields("daylight", int64(-5))}) {
		t.Errorf("zones %v", got)
	}
	if cave.ZoneGrid[3*32+5] != 1 || cave.ZoneGrid[0] != 0 || cave.ZoneGrid[4*32+18] != 0 {
		t.Error("the zones of a room, of rock and of a hidden room should be 1, 0 and 0")
	}
}

func TestCutTwice(t *testing.T) {
	a, b := mustCut(t, "secrets"), mustCut(t, "secrets")
	if !reflect.DeepEqual(a.Pieces, b.Pieces) || !reflect.DeepEqual(a.Rooms, b.Rooms) || !reflect.DeepEqual(a.Report, b.Report) {
		t.Error("two cuts differ")
	}
}

// changed returns the fixture's rules after replacing text in them.
func changed(t *testing.T, old, new string) string {
	t.Helper()
	text := document(t)
	if !strings.Contains(text, old) {
		t.Fatalf("the rules do not hold %s", old)
	}
	return strings.Replace(text, old, new, 1)
}

func TestReport(t *testing.T) {
	// Misspelled names are reported.
	for _, test := range [][3]string{
		{`"inherits": "base"`, `"inherits": "bse"`, "bse"},
		{`{"sky": true}`, `{"skyy": true}`, "zone skyy"},
	} {
		w, err := cut(t, "secrets", parse(t, changed(t, test[0], test[1])))
		if err != nil {
			t.Fatal(err)
		}
		if got := w.Report.UnusedFields; !slices.Equal(got, []string{test[2]}) {
			t.Errorf("unused fields %q, want %q", got, test[2])
		}
	}
	// Sending the field in which passages differ from walls gives them away.
	w, err := cut(t, "secrets", parse(t, changed(t, `"seconds",`, `"seconds", "solid", "no_such.field",`)))
	if err != nil {
		t.Fatal(err)
	}
	if got := len(w.Report.Telltales); got != w.Report.Passages || got != 4 {
		t.Errorf("%d telltales of %d passages, want all 4", got, w.Report.Passages)
	}
	if got := w.Report.UnusedFields; !slices.Equal(got, []string{"no_such.field"}) {
		t.Errorf("unused fields %v", got)
	}
}

// An exit that is not sent hides what is behind it, whether or not the rules
// call it hidden.
func TestUnsentExitIsHidden(t *testing.T) {
	w, err := cut(t, "secrets", parse(t, changed(t, `"hidden_exits": [{"unseen": true}]`, `"hidden_exits": []`)))
	if err != nil {
		t.Fatal(err)
	}
	if got := len(w.Rooms); got != 5 {
		t.Errorf("%d hidden rooms, want 5", got)
	}
}

// With every wall a passage, those in rock are in no piece.
func TestGaps(t *testing.T) {
	w, err := cut(t, "secrets", parse(t, changed(t, `"passages": [`, `"passages": [{"kind": "wall", "covers": false}, `)))
	if err != nil {
		t.Fatal(err)
	}
	rock := twpiece.Tile{Plane: "town", Layer: -1, X: 0, Y: 0}
	if !slices.Contains(w.Report.Gaps, rock) {
		t.Error("a passage in no piece is not reported")
	}
	if got := mustCut(t, "secrets").Report.Gaps; got != nil {
		t.Errorf("gaps %v in the world as it is", got)
	}
}

func TestUnlistedKindStaysOut(t *testing.T) {
	w, err := cut(t, "secrets", parse(t, changed(t, `"scenery", `, ``)))
	if err != nil {
		t.Fatal(err)
	}
	for _, placed := range w.Pieces {
		if bytes.Contains(w.Data(placed.Name), []byte("tree")) {
			t.Error("a kind that no rule lists is in a piece")
		}
	}
}

func TestCutRefuses(t *testing.T) {
	tests := []struct{ name, old, new, want string }{
		{"a start in a wall", `"x": 0, "y": 0`, `"x": 2, "y": 1`, "nobody can stand"},
		{"a start on no plane", `"plane": "town"`, `"plane": "moon"`, "nobody can stand"},
		{"a passage that is not sent", `"wall", "scenery"`, `"scenery"`, "would give it away"},
		{"a hidden exit that is sent", `, "unseen": false}`, `}`, "is hidden, but would be sent"},
		{"a group as a field", `"light.color"`, `"light"`, "holds a list or an object"},
		{"a list as a field", `"frames"`, `"medium"`, "holds a list or an object"},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			_, err := cut(t, "secrets", parse(t, changed(t, test.old, test.new)))
			if err == nil || !strings.Contains(err.Error(), test.want) {
				t.Errorf("error %v, want one that says %q", err, test.want)
			}
		})
	}
}

func TestParseRulesRefuses(t *testing.T) {
	tests := []struct{ name, old, new string }{
		{"another format", "piece-rules/1", "piece-rules/2"},
		{"an unknown member", `"roofs"`, `"rooves"`},
		{"an unknown body", `"round"`, `"oval"`},
		{"no start", `{"plane": "town", "layer": 0, "x": 0, "y": 0}`, ``},
		{"an empty part of a path", `"light.color"`, `"light..color"`},
		{"a list in a list", `["ground", "wall"`, `[["ground"], "wall"`},
		{"a group as a default", `"covers": false}`, `"covers": {}}`},
		{"a condition on nothing", `"when": {"solid": true}`, `"when": {}`},
		{"no condition", `"when": {"solid": true}, `, ``},
		{"a condition without a value", `"solid": true}, "is"`, `"solid": []}, "is"`},
		{"a member twice", `"roofs"`, `"hidden_exits": [], "roofs"`},
		{"a member of another case", `"roofs"`, `"Roofs"`},
		{"an inner member of another case", `"tag"`, `"Tag"`},
		{"a field twice", `"solid": false, "opaque": false`, `"solid": false, "solid": false`},
		{"something after it", "\n}\n", "\n}\n{}"},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			if _, err := twpiece.ParseRules([]byte(changed(t, test.old, test.new))); err == nil {
				t.Error("accepted")
			}
		})
	}
}

// Rules made in Go must hold Values, or conditions would silently not match.
func TestRulesOfOtherTypes(t *testing.T) {
	for _, value := range []any{1, int32(1), 2.0, []string{"a"}} {
		rules := parse(t, document(t))
		rules.Passages = []twpiece.Condition{{"solid": {value}}}
		if _, err := cut(t, "secrets", rules); err == nil {
			t.Errorf("accepted a condition on %T", value)
		}
		rules = parse(t, document(t))
		rules.Defaults["solid"] = value
		if _, err := cut(t, "secrets", rules); err == nil {
			t.Errorf("accepted a default of type %T", value)
		}
	}
}

// The conformance file, which every reader of pieces runs.
type conformance struct {
	Format  string        `json:"format"`
	Valid   []validCase   `json:"valid"`
	Invalid []invalidCase `json:"invalid"`
}

type validCase struct {
	Name  string `json:"name"`
	What  string `json:"what"`
	Data  string `json:"data"`
	Piece any    `json:"piece"`
}

type invalidCase struct {
	What string `json:"what"`
	Data string `json:"data"`
}

// plainPiece is a piece as JSON.
func plainPiece(p *twpiece.Piece) any {
	bodies := []string{"none", "square", "round"}
	looks := []any{}
	for _, l := range p.Looks {
		looks = append(looks, map[string]any{
			"tag": l.Tag, "layer": l.Layer, "subLayer": l.SubLayer, "body": bodies[l.Body],
			"opaque": l.Opaque, "roof": l.Roof, "ownLayerOnly": l.OwnLayerOnly, "fields": l.Fields,
		})
	}
	things := [][3]int64{}
	for _, thing := range p.Things {
		things = append(things, [3]int64{int64(thing.Tile), int64(thing.Look), int64(thing.Z)})
	}
	zones := p.Zones
	if zones == nil {
		zones = []map[string]twpiece.Value{}
	}
	ground := p.Ground
	if ground == nil {
		ground = [][]uint32{}
	}
	return map[string]any{
		"chunkSize": p.ChunkSize, "zones": zones, "looks": looks, "ground": ground,
		"heights": p.Heights, "zoneGrid": p.ZoneGrid, "things": things,
	}
}

func TestConformanceFile(t *testing.T) {
	file := conformance{Format: "tilewright.piece-conformance/1"}
	valid := func(what string, data []byte) {
		p, err := twpiece.Decode(data)
		if err != nil {
			t.Fatalf("%s: %v", what, err)
		}
		again, err := p.Encode()
		if err != nil || !bytes.Equal(again, data) {
			t.Errorf("%s: encoding what was decoded gives other bytes (%v)", what, err)
		}
		file.Valid = append(file.Valid, validCase{twpiece.NameOf(data).String(), what, base64.StdEncoding.EncodeToString(data), plainPiece(p)})
	}
	w := mustCut(t, "secrets")
	for _, placed := range w.Pieces {
		valid(fmt.Sprintf("%s, layer %d", placed.Plane, placed.Layer), w.Data(placed.Name))
	}
	for i, room := range w.Rooms {
		valid(fmt.Sprintf("hidden room %d", i), w.Data(room.Pieces[0].Name))
	}
	for _, example := range examples(t) {
		valid(example.what, example.data)
	}
	for _, broken := range brokenPieces() {
		if _, err := twpiece.Decode(broken.data); err == nil {
			t.Errorf("accepted a broken piece: %s", broken.what)
		}
		file.Invalid = append(file.Invalid, invalidCase{broken.what, base64.StdEncoding.EncodeToString(broken.data)})
	}
	data, err := json.MarshalIndent(file, "", " ")
	if err != nil {
		t.Fatal(err)
	}
	// Grids on one line each.
	data = append(compactNumbers(data), '\n')
	path := filepath.Join(fixtures, "conformance.json")
	if os.Getenv("TILEWRIGHT_UPDATE_PIECE_FIXTURES") == "1" {
		if err := os.WriteFile(path, data, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	stored, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(bytes.ReplaceAll(stored, []byte("\r\n"), []byte("\n")), data) {
		t.Error("conformance.json is not what this test writes; see fixtures/pieces/README.md")
	}
}

func compactNumbers(data []byte) []byte {
	var out []byte
	lines := strings.Split(string(data), "\n")
	number := func(line string) bool {
		line = strings.TrimSuffix(strings.TrimSpace(line), ",")
		return line != "" && strings.Trim(line, "-0123456789") == ""
	}
	for i, line := range lines {
		if number(line) || i > 0 && number(lines[i-1]) && strings.HasPrefix(strings.TrimSpace(line), "]") {
			line = strings.TrimSpace(line)
		} else if i > 0 {
			out = append(out, '\n')
		}
		out = append(out, line...)
	}
	return out
}

type example struct {
	what string
	data []byte
}

// examples are pieces with what the fixture world does not have.
func examples(t *testing.T) []example {
	t.Helper()
	encode := func(what string, p *twpiece.Piece) example {
		data, err := p.Encode()
		if err != nil {
			t.Fatalf("%s: %v", what, err)
		}
		return example{what, data}
	}
	const most = 1<<53 - 1
	return []example{
		encode("one empty tile", &twpiece.Piece{ChunkSize: 1, Heights: []int32{0}, ZoneGrid: []uint32{0}}),
		encode("the largest and smallest values", &twpiece.Piece{
			ChunkSize: 1, Heights: []int32{-1 << 31}, ZoneGrid: []uint32{1},
			Zones: []map[string]twpiece.Value{{"high": int64(most), "low": int64(-most), "tiny": 5e-324, "vast": -1.7976931348623157e308}},
			Looks: []twpiece.Look{
				{SubLayer: 32767, Roof: true, Fields: map[string]twpiece.Value{}},
				{Tag: "é", Layer: "層", SubLayer: -32768, Body: twpiece.BodyRound, Opaque: true, OwnLayerOnly: true,
					Fields: map[string]twpiece.Value{"": nil}},
			}[:1],
			Things: []twpiece.Thing{{Look: 0, Z: 1<<31 - 1}, {Look: 0, Z: -1 << 31}},
		}),
		encode("names that need care", &twpiece.Piece{
			ChunkSize: 1, Heights: []int32{0}, ZoneGrid: []uint32{0}, Ground: [][]uint32{{1}},
			Looks: []twpiece.Look{{Tag: "é", Layer: "層", SubLayer: -32768, Body: twpiece.BodyRound, Opaque: true, OwnLayerOnly: true,
				Fields: map[string]twpiece.Value{"__proto__": "", "constructor": true, "\U0001F9F1": false, "\uFFFD": "\uFEFFx"}}},
		}),
	}
}

// brokenPieces each break one rule of docs/spec/PIECE.md.
func brokenPieces() []example {
	join := func(parts ...string) []byte { return []byte(strings.Join(parts, "")) }
	const head = "TWPC\x01\x01"
	// One tile, one string "a", nothing else.
	const text = "\x00\x01\x01a"
	field := func(value string) []byte { return join(head, text, "\x01\x01\x00", value, "\x00\x00\x00\x00") }
	look := func(value string) []byte { return join(head, text, "\x00\x01", value, "\x00\x00\x00") }
	thing := func(value string) []byte { return join(head, text, "\x00\x01\x00\x00\x00\x00\x00\x00\x00", value) }
	return []example{
		{"nothing", nil},
		{"another magic", join("TWPD\x01\x01\x00\x00\x00\x00\x00\x00\x00")},
		{"another version", join("TWPC\x02\x01\x00\x00\x00\x00\x00\x00\x00")},
		{"a chunk size of 0", join("TWPC\x01\x00\x00\x00\x00\x00\x00")},
		{"nine ground layers", join(head, "\x09\x00\x00\x00", strings.Repeat("\x00", 12))},
		{"a byte after its end", join(head, "\x00\x00\x00\x00\x00\x00\x00", "\x00")},
		{"one byte too few", join(head, "\x00\x00\x00\x00\x00\x00")},
		{"a number with a needless byte", join(head, "\x00\x00\x00\x00\x80\x00\x00\x00")},
		{"a number without an end", join(head, "\x00\x00\x00\x00\x80\x80\x80")},
		{"a height past 32 bits", join(head, "\x00\x00\x00\x00\x80\x80\x80\x80\x10\x00\x00")},
		{"a number past 64 bits", join(head, "\x00\x00\x00\x00\xff\xff\xff\xff\xff\xff\xff\xff\xff\x7f\x00\x00")},
		{"more strings than bytes", join(head, "\x00\xff\xff\x03\x00\x00\x00\x00\x00")},
		{"too many strings", join(head, "\x00\x81\x80\x04", strings.Repeat("\x00", 70000))},
		{"a string of 1025 bytes", join(head, "\x00\x01\x81\x08", strings.Repeat("a", 1025), "\x00\x00\x00\x00\x00")},
		{"a string past the end", join(head, "\x00\x01\x20a\x00\x00\x00\x00\x00")},
		{"a string that is not UTF-8", join(head, "\x00\x01\x01\xff\x00\x00\x00\x00\x00")},
		{"a string with half a surrogate pair", join(head, "\x00\x01\x03\xed\xa0\x80\x00\x00\x00\x00\x00")},
		{"equal strings", join(head, "\x00\x02\x01a\x01a\x00\x00\x00\x00\x00")},
		{"strings out of order", join(head, "\x00\x02\x01b\x01a\x00\x00\x00\x00\x00")},
		{"a zone out of range", join(head, "\x00\x00\x00\x00\x00\x01\x00")},
		{"a cell of ground out of range", join(head, "\x01\x00\x00\x00\x01\x00\x00\x00")},
		{"65 fields", join(head, text, "\x01\x41", strings.Repeat("\x00\x00", 65), "\x00\x00\x00\x00")},
		{"a field twice", join(head, text, "\x01\x02\x00\x00\x00\x00\x00\x00\x00\x00")},
		{"a field without a name", join(head, "\x00\x01\x00\x01\x01\x00\x00\x00\x00\x00\x00")},
		{"a field's name out of range", join(head, text, "\x01\x01\x01\x00\x00\x00\x00\x00")},
		{"an unknown kind of value", field("\x06")},
		{"an integer past 2^53-1", field("\x02\x80\x80\x80\x80\x80\x80\x80\x10")},
		{"a negative zero", field("\x03\x00")},
		{"a number that is infinite", field("\x04\x00\x00\x00\x00\x00\x00\xf0\x7f")},
		{"a number that is not one", field("\x04\x00\x00\x00\x00\x00\x00\xf8\x7f")},
		{"a whole number as a fraction", field("\x04\x00\x00\x00\x00\x00\x00\xf0\x3f")},
		{"half a number", join(head, text, "\x01\x01\x00\x04\x00\x00")},
		{"a value's string out of range", field("\x05\x01")},
		{"an unknown body", look("\x00\x00\x00\x03\x00")},
		{"unknown flags", look("\x00\x00\x00\x20\x00")},
		{"a sub-layer past 16 bits", look("\x00\x00\x80\x80\x04\x00\x00")},
		{"a tag out of range", look("\x02\x00\x00\x00\x00")},
		{"an empty tag", join(head, "\x00\x01\x00\x00\x01\x01\x00\x00\x00\x00\x00\x00\x00")},
		{"a thing on no tile", thing("\x01\x01\x00\x00")},
		{"a thing without a look", thing("\x01\x00\x01\x00")},
		{"a thing of no looks", join(head, "\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00")},
		{"fewer things than it says", thing("\x02\x00\x00\x00")},
	}
}

// Every shorter copy of a piece is refused, and any changed byte either is
// or still gives a piece that encodes to the same bytes.
func TestDamagedPieces(t *testing.T) {
	w := mustCut(t, "secrets")
	data := w.Data(w.Pieces[1].Name)
	for length := range data {
		if _, err := twpiece.Decode(data[:length]); err == nil {
			t.Fatalf("accepted the first %d of %d bytes", length, len(data))
		}
	}
	for i := range data {
		for _, change := range []byte{1, 0x80, 0xff} {
			damaged := bytes.Clone(data)
			damaged[i] ^= change
			checkDecode(t, damaged)
		}
	}
}

func checkDecode(t *testing.T, data []byte) {
	t.Helper()
	p, err := twpiece.Decode(data)
	if err != nil {
		return
	}
	// Strings that nothing uses are allowed, but not written again.
	again, err := p.Encode()
	if err != nil {
		t.Fatalf("a decoded piece does not encode: %v", err)
	}
	q, err := twpiece.Decode(again)
	if err != nil || !reflect.DeepEqual(p, q) {
		t.Fatalf("a piece changes when it is encoded and decoded: %v", err)
	}
}

func FuzzDecode(f *testing.F) {
	for _, broken := range brokenPieces() {
		f.Add(broken.data)
	}
	f.Add([]byte("TWPC\x01\x01\x00\x01\x01a\x00\x01\x01\x00\x00\x00\x01\x00\x01\x00\x00\x01\x00\x00\x00"))
	f.Fuzz(checkDecode)
}

func TestEncodeRefuses(t *testing.T) {
	base := func() *twpiece.Piece {
		return &twpiece.Piece{ChunkSize: 1, Heights: []int32{0}, ZoneGrid: []uint32{0}, Ground: [][]uint32{{0}}, Looks: []twpiece.Look{{}}}
	}
	fields := func(value twpiece.Value) func(*twpiece.Piece) {
		return func(p *twpiece.Piece) { p.Looks[0].Fields = map[string]twpiece.Value{"a": value} }
	}
	tests := map[string]func(*twpiece.Piece){
		"no chunk size":       func(p *twpiece.Piece) { p.ChunkSize = 0 },
		"short heights":       func(p *twpiece.Piece) { p.Heights = nil },
		"short ground":        func(p *twpiece.Piece) { p.Ground[0] = nil },
		"nine ground layers":  func(p *twpiece.Piece) { p.Ground = make([][]uint32, 9) },
		"cell out of range":   func(p *twpiece.Piece) { p.Ground[0][0] = 2 },
		"zone out of range":   func(p *twpiece.Piece) { p.ZoneGrid[0] = 1 },
		"tile out of range":   func(p *twpiece.Piece) { p.Things = []twpiece.Thing{{Tile: 1}} },
		"look out of range":   func(p *twpiece.Piece) { p.Things = []twpiece.Thing{{Look: 1}} },
		"unknown body":        func(p *twpiece.Piece) { p.Looks[0].Body = 3 },
		"long string":         fields(strings.Repeat("a", 1025)),
		"string not UTF-8":    fields("\xff"),
		"integer too large":   fields(int64(1 << 53)),
		"whole float":         fields(2.0),
		"value of a type":     fields(int(2)),
		"nil value":           fields(nil),
		"field without name":  func(p *twpiece.Piece) { p.Looks[0].Fields = map[string]twpiece.Value{"": true} },
		"65 fields":           func(p *twpiece.Piece) { p.Looks[0].Fields = many(65) },
		"longer than allowed": func(p *twpiece.Piece) { p.Looks = make([]twpiece.Look, 1<<16); giant(p) },
	}
	for _, name := range slices.Sorted(maps.Keys(tests)) {
		p := base()
		tests[name](p)
		if _, err := p.Encode(); err == nil {
			t.Errorf("%s: accepted", name)
		}
	}
	if _, err := base().Encode(); err != nil {
		t.Errorf("the piece they are made from: %v", err)
	}
}

func many(count int) map[string]twpiece.Value {
	out := map[string]twpiece.Value{}
	for i := range count {
		out[fmt.Sprint("f", i)] = true
	}
	return out
}

func giant(p *twpiece.Piece) {
	fields := many(8)
	for i := range p.Looks {
		p.Looks[i].Fields = fields
	}
}
