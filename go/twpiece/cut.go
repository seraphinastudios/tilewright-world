// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package twpiece

import (
	"cmp"
	"context"
	"encoding/binary"
	"errors"
	"fmt"
	"maps"
	"slices"

	"github.com/seraphinastudios/tilewright-world/go/twpack"
)

// maxInheritance is the longest chain of definitions that take fields from
// each other.
const maxInheritance = 32

// Position is a chunk's place in a pack.
type Position struct {
	Plane  string
	Layer  int32
	CX, CY int64
}

// Placed is a piece at a chunk's place. Equal chunks share one piece.
type Placed struct {
	Position
	Name Name
}

// Room is a hidden room.
type Room struct {
	// First is its first tile, by plane, layer and chunk as the pack orders
	// them. Unlike the room's index, it stays when other places change.
	First Tile
	// Tiles is how many tiles of it one can stand on, without any that lie
	// under the open sky and are in ordinary pieces.
	Tiles int
	// Open: it can be seen from an ordinary place, over something that
	// blocks the way there. It is probably not hidden on purpose.
	Open bool
	// Pieces are the room's own pieces. Where one of them and an ordinary
	// piece of the same chunk both hold a tile, the room's counts.
	Pieces []Placed
}

// Count says how many objects there are, and how many of them are sent.
type Count struct{ All, Shown int }

// Report holds what Cut noticed, to check the rules by. It names secrets:
// do not log it where players' helpers can read.
type Report struct {
	// Kinds counts the objects by the value of the rules' Kind field.
	Kinds map[string]Count
	// UnusedFields are fields the rules name but nothing in the pack has,
	// those of zones as "zone FIELD". They are probably misspelled,
	// which can publish a secret: a server should not start with any.
	UnusedFields []string
	// Telltales are passages in ordinary pieces on a tile like no other: the
	// pieces hold no wall with the same ground, zone and things. A player
	// who compares pieces could notice them.
	Telltales []Tile
	// BlockedExits are visible exits on a tile that nobody can stand on, or
	// that lead to one. Cut does not follow them.
	BlockedExits []Tile
	// Gaps are tiles of passages that are in no piece, because the passage is
	// more than two tiles thick. Who walks through does not see them.
	Gaps []Tile
	// Holes are tiles in zones with a sky that are left out only because of
	// something above them that is left out too. A player sees nothing there.
	Holes []Tile
	// Walkable counts the tiles one can stand on, Reached those reached
	// from the starts, and Passages the tiles with a passage.
	Walkable, Reached, Passages int
	// LeftOut counts the tiles that have something to send but are in no
	// piece, such as solid rock.
	LeftOut int
}

// World is a pack cut into pieces.
type World struct {
	// Pieces are the ordinary ones, by plane, layer, cx and cy.
	Pieces []Placed
	// Rooms are the hidden rooms. Tell a player nothing about one that they
	// have not found.
	Rooms  []Room
	Report Report

	data   map[Name][]byte
	grid   *grid
	planes []string
}

// Data returns a piece's data, or nil if there is none with that name. It
// also finds pieces of hidden rooms: a name can be known only to who was
// given it, or already has the content. The caller must not change it.
func (w *World) Data(name Name) []byte { return w.data[name] }

// RoomAt returns the index in Rooms of the hidden room a tile belongs to,
// and false for any other tile. Only tiles one can stand on belong to a
// room: a passage does not, though the room's pieces hold it. One under the open sky can, if it leads into the room.
func (w *World) RoomAt(tile Tile) (int, bool) {
	plane := slices.Index(w.planes, tile.Plane)
	if plane < 0 {
		return 0, false
	}
	c, index := w.grid.at(place{int32(plane), tile.Layer, tile.X, tile.Y})
	if c == nil || c.region[index] < regionRooms {
		return 0, false
	}
	return int(c.region[index] - regionRooms), true
}

// Cut cuts a pack that Pack.Verify has accepted. The same pack and rules
// always give the same result.
func Cut(ctx context.Context, pack *twpack.Pack, rules *Rules) (*World, error) {
	c, err := newCutter(ctx, pack, rules)
	if err != nil {
		return nil, err
	}
	if err := c.read(); err != nil {
		return nil, err
	}
	return c.cut()
}

// content is what the rules let through of a chunk.
type content struct {
	ground  [][]uint32
	heights []int32
	zones   []uint32
	things  []shown
}

// shown is a thing that is sent. Look is an index into the cutter's looks.
type shown struct {
	tile uint16
	look uint32
	z    int32
}

type showRule struct {
	when   condition
	tag    string
	fields []int
}

type bodyRule struct {
	when condition
	body Body
}

type cutter struct {
	ctx     context.Context
	pack    *twpack.Pack
	rules   *Rules
	profile twpack.Profile

	fields *fieldSet
	show   []showRule
	bodies []bodyRule
	opaque, ground, doors, passages,
	hiddenExits, roofs []condition
	kind, layerField int

	zoneFields *fieldSet
	zoneSend   []int
	openSky    []condition

	strings     map[uint32]string
	documents   map[string]map[string]any
	definitions map[string]values
	// inherits: a definition has the field that names another.
	inherits bool

	looks     []Look
	lookIndex map[string]uint32
	plain     map[plainKey]result
	// zones holds the fields of each zone sent.
	zones     []map[string]Value
	zoneIndex map[string]uint32

	planes  []string
	grid    *grid
	content map[chunkKey]*content
	sky     map[chunkKey]*[cells]bool
	report  Report
}

// plainKey is an object without fields of its own, of which there are many
// alike.
type plainKey struct {
	proto    string
	layer    uint16
	subLayer int16
	own      bool
}

// result is what the rules say of an object. look is an index plus one, or
// 0 when it is not sent.
type result struct {
	flags      flag
	look       uint32
	hiddenExit bool
	kind       string
}

func newCutter(ctx context.Context, pack *twpack.Pack, rules *Rules) (*cutter, error) {
	if err := rules.check(); err != nil {
		return nil, fmt.Errorf("piece rules: %w", err)
	}
	profile, err := pack.Profile(ctx)
	if err != nil {
		return nil, err
	}
	fields := newFieldSet(rules.objectPaths(), rules.Defaults)
	zoneFields := newFieldSet(rules.zonePaths(), nil)
	c := &cutter{
		ctx: ctx, pack: pack, rules: rules, profile: profile,
		fields: fields,
		opaque: fields.compileAll(rules.Opaque), ground: fields.compileAll(rules.Ground),
		doors: fields.compileAll(rules.Doors), passages: fields.compileAll(rules.Passages),
		hiddenExits: fields.compileAll(rules.HiddenExits), roofs: fields.compileAll(rules.Roofs),
		kind: fields.index(rules.Kind), layerField: fields.index(rules.LayerField),
		zoneFields: zoneFields, openSky: zoneFields.compileAll(rules.Zones.OpenSky),
		strings: map[uint32]string{}, documents: map[string]map[string]any{}, definitions: map[string]values{},
		lookIndex: map[string]uint32{}, plain: map[plainKey]result{}, zoneIndex: map[string]uint32{},
		grid: newGrid(), content: map[chunkKey]*content{}, sky: map[chunkKey]*[cells]bool{},
		report: Report{Kinds: map[string]Count{}},
	}
	for _, show := range rules.Show {
		rule := showRule{when: fields.compile(show.When), tag: show.Tag}
		for _, path := range show.Fields {
			rule.fields = append(rule.fields, fields.index(path))
		}
		c.show = append(c.show, rule)
	}
	for _, body := range rules.Bodies {
		c.bodies = append(c.bodies, bodyRule{fields.compile(body.When), bodies[body.Is]})
	}
	for _, path := range rules.Zones.Fields {
		c.zoneSend = append(c.zoneSend, zoneFields.index(path))
	}
	return c, nil
}

func (c *cutter) text(id uint32) (string, error) {
	if text, ok := c.strings[id]; ok {
		return text, nil
	}
	text, ok, err := c.pack.String(c.ctx, id)
	if err != nil {
		return "", err
	}
	if !ok {
		return "", fmt.Errorf("pieces: the pack has no string %d", id)
	}
	c.strings[id] = text
	return text, nil
}

func (c *cutter) read() error {
	for definition, err := range c.pack.DefinitionsOfType(c.ctx, "proto") {
		if err != nil {
			return err
		}
		document, err := parseJSON(definition.Document)
		if err != nil {
			return err
		}
		root, _ := document.(map[string]any)
		fields, _ := root["fields"].(map[string]any)
		c.documents[definition.ID] = fields
	}
	for plane, err := range c.pack.Planes(c.ctx) {
		if err != nil {
			return err
		}
		if plane.ChunkSize != chunkSize {
			return fmt.Errorf("pieces: plane %s does not have chunks of %d tiles", plane.ID, chunkSize)
		}
		c.planes = append(c.planes, plane.ID)
	}
	for index := range c.planes {
		if err := c.readPlane(int32(index)); err != nil {
			return fmt.Errorf("pieces: plane %s: %w", c.planes[index], err)
		}
	}
	c.report.UnusedFields = c.fields.unused("")
	if c.rules.Inherits != "" && !c.inherits {
		c.report.UnusedFields = append(c.report.UnusedFields, c.rules.Inherits)
	}
	c.report.UnusedFields = append(c.report.UnusedFields, c.zoneFields.unused("zone ")...)
	return nil
}

// definition returns the values of a definition over those it inherits.
func (c *cutter) definition(id string, depth int) (values, error) {
	if v, ok := c.definitions[id]; ok {
		return v, nil
	}
	if depth > maxInheritance {
		return nil, fmt.Errorf("definition %s inherits from more than %d others, or from itself", id, maxInheritance)
	}
	document, ok := c.documents[id]
	if !ok {
		return nil, fmt.Errorf("the pack has no definition proto/%s", id)
	}
	v := make(values, len(c.fields.paths))
	if c.rules.Inherits != "" {
		if base, ok := document[c.rules.Inherits].(string); ok {
			c.inherits = true
			inherited, err := c.definition(base, depth+1)
			if err != nil {
				return nil, err
			}
			copy(v, inherited)
		}
	}
	for name, value := range document {
		if err := c.fields.set(v, name, value); err != nil {
			return nil, fmt.Errorf("definition %s: %w", id, err)
		}
	}
	c.definitions[id] = v
	return v, nil
}

// object applies the rules to an object of a prototype. set overlays the
// fields it has itself, if any.
func (c *cutter) object(key plainKey, set func(values) error) (result, error) {
	if set == nil {
		if r, ok := c.plain[key]; ok {
			return r, nil
		}
	}
	v, err := c.definition(key.proto, 0)
	if err != nil {
		return result{}, err
	}
	if set != nil {
		v = slices.Clone(v)
		if err := set(v); err != nil {
			return result{}, err
		}
	}
	r, err := c.judge(key, v)
	if err != nil {
		return result{}, fmt.Errorf("an object of %s: %w", key.proto, err)
	}
	if set == nil {
		c.plain[key] = r
	}
	return r, nil
}

func (c *cutter) judge(key plainKey, v values) (result, error) {
	f := c.fields
	r := result{hiddenExit: f.matchAny(c.hiddenExits, v)}
	if c.kind >= 0 {
		r.kind, _ = f.get(v, c.kind).(string)
	}
	body := BodyNone
	for _, rule := range c.bodies {
		if f.match(rule.when, v) {
			body = rule.body
			break
		}
	}
	passage := f.matchAny(c.passages, v)
	switch {
	case passage:
		body = BodySquare
		r.flags |= hasPassage
	case f.matchAny(c.doors, v):
		r.flags |= hasDoor
	case body == BodySquare:
		r.flags |= hasSquare
	case body == BodyRound:
		r.flags |= hasRound
	}
	if f.matchAny(c.opaque, v) {
		r.flags |= isOpaque
	}
	if f.matchAny(c.ground, v) {
		r.flags |= hasGround
	}
	if f.matchAny(c.roofs, v) {
		r.flags |= hasRoof
	}
	for _, rule := range c.show {
		if !f.match(rule.when, v) {
			continue
		}
		look := Look{Tag: rule.tag, SubLayer: key.subLayer, Body: body, OwnLayerOnly: key.own,
			Opaque: r.flags&isOpaque != 0, Roof: r.flags&hasRoof != 0}
		if key.layer > 0 {
			look.Layer = c.profile.RenderLayers[key.layer-1]
		} else if c.layerField >= 0 {
			look.Layer, _ = f.get(v, c.layerField).(string)
		}
		var err error
		if look.Fields, err = f.pick(rule.fields, v); err != nil {
			return result{}, err
		}
		r.flags |= isShown
		r.look = c.intern(look) + 1
		return r, nil
	}
	if passage {
		return result{}, errors.New("a passage would not be sent, which would give it away")
	}
	return r, nil
}

// intern returns the index of a look among all of the pack's.
func (c *cutter) intern(look Look) uint32 {
	key := fmt.Sprintf("%q %q %d %d %t %t %t %s", look.Tag, look.Layer, look.SubLayer, look.Body,
		look.Opaque, look.Roof, look.OwnLayerOnly, fieldsKey(look.Fields))
	index, ok := c.lookIndex[key]
	if !ok {
		index = uint32(len(c.looks))
		c.looks = append(c.looks, look)
		c.lookIndex[key] = index
	}
	return index
}

// fieldsKey is the same for equal fields only.
func fieldsKey(fields map[string]Value) string {
	names := make([]string, 0, len(fields))
	for name := range fields {
		names = append(names, name)
	}
	slices.Sort(names)
	var key []byte
	for _, name := range names {
		key = fmt.Appendf(key, "%q %T %#v;", name, fields[name], fields[name])
	}
	return string(key)
}

// zone is what the rules say of a zone: its index plus one, or 0 when it
// has nothing to send, and whether it has a sky.
type zone struct {
	index uint32
	sky   bool
}

func (c *cutter) readZones(plane string) (map[string]zone, error) {
	type entry struct {
		parent     string
		properties map[string]any
	}
	entries := map[string]entry{}
	for z, err := range c.pack.Zones(c.ctx, plane) {
		if err != nil {
			return nil, err
		}
		document, err := parseJSON(z.Document)
		if err != nil {
			return nil, err
		}
		root, _ := document.(map[string]any)
		parent, _ := root["parent"].(string)
		properties, _ := root["properties"].(map[string]any)
		entries[z.ID] = entry{parent, properties}
	}
	zones := map[string]zone{"": {sky: c.zoneFields.matchAny(c.openSky, make(values, len(c.zoneFields.paths)))}}
	for id := range entries {
		var chain []map[string]any
		for at := id; at != ""; at = entries[at].parent {
			if len(chain) > len(entries) {
				return nil, fmt.Errorf("the parents of zone %s form a cycle", id)
			}
			chain = append(chain, entries[at].properties)
		}
		v := make(values, len(c.zoneFields.paths))
		for _, properties := range slices.Backward(chain) {
			for name, value := range properties {
				if err := c.zoneFields.set(v, name, value); err != nil {
					return nil, fmt.Errorf("zone %s: %w", id, err)
				}
			}
		}
		fields, err := c.zoneFields.pick(c.zoneSend, v)
		if err != nil {
			return nil, fmt.Errorf("zone %s: %w", id, err)
		}
		z := zone{sky: c.zoneFields.matchAny(c.openSky, v)}
		if len(fields) > 0 {
			key := fieldsKey(fields)
			if _, ok := c.zoneIndex[key]; !ok {
				c.zones = append(c.zones, fields)
				c.zoneIndex[key] = uint32(len(c.zones))
			}
			z.index = c.zoneIndex[key]
		}
		zones[id] = z
	}
	return zones, nil
}

func (c *cutter) readPlane(plane int32) error {
	id := c.planes[plane]
	zones, err := c.readZones(id)
	if err != nil {
		return err
	}
	row, _, err := c.pack.Plane(c.ctx, id)
	if err != nil {
		return err
	}
	document, err := parseJSON(row.Document)
	if err != nil {
		return err
	}
	root, _ := document.(map[string]any)
	defaultZone, _ := root["default_zone"].(string)

	var layers []int32
	for layer, err := range c.pack.Layers(c.ctx, id) {
		if err != nil {
			return err
		}
		layers = append(layers, layer)
	}
	for _, layer := range layers {
		var keys []twpack.ChunkKey
		for key, err := range c.pack.ChunkKeys(c.ctx, id, layer) {
			if err != nil {
				return err
			}
			keys = append(keys, key)
		}
		for _, key := range keys {
			if err := c.readChunk(chunkKey{plane, layer, key.CX, key.CY}, zones, defaultZone); err != nil {
				return fmt.Errorf("layer %d, chunk %d,%d: %w", layer, key.CX, key.CY, err)
			}
		}
	}
	for stairwell, err := range c.pack.Stairwells(c.ctx, id) {
		if err != nil {
			return err
		}
		if err := c.readStairwell(plane, &stairwell, zones[defaultZone]); err != nil {
			return fmt.Errorf("stairwell %s: %w", stairwell.ID, err)
		}
	}
	return nil
}

// addChunk returns the chunk at a place, if need be a new one, all of it in
// the given zone.
func (c *cutter) addChunk(key chunkKey, z zone) (*chunk, *content) {
	if chunk := c.grid.byKey[key]; chunk != nil {
		return chunk, c.content[key]
	}
	in := &content{heights: make([]int32, cells), zones: make([]uint32, cells)}
	for range c.profile.GroundLayers {
		in.ground = append(in.ground, make([]uint32, cells))
	}
	sky := &[cells]bool{}
	for tile := range cells {
		in.zones[tile], sky[tile] = z.index, z.sky
	}
	c.content[key], c.sky[key] = in, sky
	return c.grid.add(key), in
}

func (c *cutter) readChunk(key chunkKey, zones map[string]zone, defaultZone string) error {
	from, ok, err := c.pack.Chunk(c.ctx, c.planes[key.plane], key.layer, key.cx, key.cy)
	if err != nil {
		return err
	}
	if !ok || len(from.Ground) != len(c.profile.GroundLayers) {
		return errors.New("the chunk is not there, or its ground layers are not the profile's")
	}
	to, in := c.addChunk(key, zones[""])
	sky := c.sky[key]
	palette := make([]string, len(from.Palette)+1)
	for i, id := range from.Palette {
		if palette[i+1], err = c.text(id); err != nil {
			return err
		}
	}
	palette[0] = defaultZone
	for tile, cell := range from.Zones {
		zone, ok := zones[palette[cell]]
		if !ok {
			return fmt.Errorf("the plane has no zone %s", palette[cell])
		}
		in.zones[tile] = zone.index
		sky[tile] = zone.sky
	}
	copy(in.heights, from.Heights)
	for layer, grid := range from.Ground {
		for tile, cell := range grid {
			if cell == 0 {
				continue
			}
			r, err := c.object(plainKey{proto: palette[cell], layer: c.groundLayer(layer)}, nil)
			if err != nil {
				return err
			}
			to.flags[tile] |= r.flags | hasGround
			in.ground[layer][tile] = r.look
		}
	}
	for i := range from.Objects {
		if err := c.readObject(key, to, in, &from.Objects[i]); err != nil {
			return err
		}
	}
	return nil
}

// groundLayer is the render layer of a ground layer, as an object has it.
func (c *cutter) groundLayer(layer int) uint16 {
	return uint16(slices.Index(c.profile.RenderLayers, c.profile.GroundLayers[layer]) + 1)
}

func (c *cutter) readObject(key chunkKey, to *chunk, in *content, object *twpack.Object) error {
	proto, err := c.text(object.Proto)
	if err != nil {
		return err
	}
	if int(object.Layer) > len(c.profile.RenderLayers) {
		return errors.New("an object is on a render layer that the profile does not have")
	}
	var set func(values) error
	if len(object.Fields) > 0 {
		set = func(v values) error { return c.setFields(v, object.Fields) }
	}
	r, err := c.object(plainKey{proto: proto, layer: object.Layer, subLayer: object.SubLayer}, set)
	if err != nil {
		return err
	}
	count := c.report.Kinds[r.kind]
	count.All++
	at := key.place(int(object.Tile))
	c.put(to, in, object.Tile, object.Z, r)
	if r.look != 0 {
		count.Shown++
	}
	c.report.Kinds[r.kind] = count
	if object.Portal == nil {
		return nil
	}
	if r.hiddenExit && r.look != 0 {
		return fmt.Errorf("an exit of %s is hidden, but would be sent", proto)
	}
	if r.look == 0 {
		// Nobody sees it, whatever the rules call it.
		return nil
	}
	target, err := c.target(key.plane, object.Portal)
	if err != nil {
		return err
	}
	c.grid.links[at] = append(c.grid.links[at], target)
	return nil
}

func (c *cutter) put(to *chunk, in *content, tile uint16, z int32, r result) {
	to.flags[tile] |= r.flags
	if r.look != 0 {
		in.things = append(in.things, shown{tile, r.look - 1, z})
	}
}

func (c *cutter) setFields(v values, fields []twpack.Field) error {
	for _, field := range fields {
		name, err := c.text(field.Name)
		if err != nil {
			return err
		}
		if c.fields.byTop[name] == nil {
			continue
		}
		var value any
		switch field.Kind {
		case twpack.FieldBool:
			value = field.Bool
		case twpack.FieldInteger:
			value = field.Integer
		case twpack.FieldNumber:
			value = field.Number
		case twpack.FieldString:
			if value, err = c.text(field.String); err != nil {
				return err
			}
		case twpack.FieldJSON:
			if value, err = parseJSON(field.JSON); err != nil {
				return err
			}
		}
		if err := c.fields.set(v, name, value); err != nil {
			return err
		}
	}
	return nil
}

func (c *cutter) target(plane int32, portal *twpack.Portal) (place, error) {
	if portal.Plane != 0 {
		id, err := c.text(portal.Plane)
		if err != nil {
			return place{}, err
		}
		if plane = int32(slices.Index(c.planes, id)); plane < 0 {
			return place{}, fmt.Errorf("the pack has no plane %s", id)
		}
	}
	if portal.Kind == twpack.PortalLocation {
		return place{plane, portal.Layer, portal.X, portal.Y}, nil
	}
	id, err := c.text(portal.Anchor)
	if err != nil {
		return place{}, err
	}
	anchor, ok, err := c.pack.Anchor(c.ctx, c.planes[plane], id)
	if err != nil {
		return place{}, err
	}
	if !ok {
		return place{}, fmt.Errorf("plane %s has no anchor %s", c.planes[plane], id)
	}
	return place{plane, anchor.Layer, anchor.X, anchor.Y}, nil
}

// readStairwell adds a stairwell's steps as things, and the way between its
// ends. empty is the zone of a chunk that the pack does not have.
func (c *cutter) readStairwell(plane int32, stairwell *twpack.Stairwell, empty zone) error {
	hidden := false
	for _, step := range stairwell.Steps {
		at := place{plane, step.Layer, step.X, step.Y}
		r, err := c.object(plainKey{proto: step.Proto, own: stairwell.HiddenOnOtherLayers}, nil)
		if err != nil {
			return err
		}
		if r.hiddenExit && r.look != 0 {
			return fmt.Errorf("the step %s is hidden, but would be sent", step.Proto)
		}
		hidden = hidden || r.look == 0
		to, in := c.addChunk(at.key(), empty)
		c.put(to, in, uint16(at.tile()), 0, r)
	}
	first, last := stairwell.Steps[0], stairwell.Steps[len(stairwell.Steps)-1]
	low, high := place{plane, first.Layer, first.X, first.Y}, place{plane, last.Layer, last.X, last.Y}
	if low.layer > high.layer {
		low, high = high, low
	}
	if hidden {
		return nil
	}
	if stairwell.Direction != twpack.DirectionDown {
		c.grid.links[low] = append(c.grid.links[low], high)
	}
	if stairwell.Direction != twpack.DirectionUp {
		c.grid.links[high] = append(c.grid.links[high], low)
	}
	return nil
}

func (c *cutter) tile(p place) Tile { return Tile{c.planes[p.plane], p.layer, p.x, p.y} }

func (c *cutter) cut() (*World, error) {
	starts := make([]place, len(c.rules.Starts))
	for i, start := range c.rules.Starts {
		starts[i] = place{int32(slices.Index(c.planes, start.Plane)), start.Layer, start.X, start.Y}
		if !c.grid.flags(starts[i]).walkable() {
			return nil, fmt.Errorf("pieces: nobody can stand on the start %v", start)
		}
	}
	// Stairwells may have added chunks after the others.
	slices.SortFunc(c.grid.chunks, compareChunks)
	c.grid.cover(func(chunk *chunk, tile int) bool { return c.sky[chunk.key][tile] })
	c.grid.ordinary(starts)
	w := &World{data: map[Name][]byte{}, grid: c.grid, planes: c.planes}
	for _, chunk := range c.grid.chunks {
		slices.SortStableFunc(c.content[chunk.key].things, func(a, b shown) int { return cmp.Compare(a.tile, b.tile) })
		placed, ok, err := c.piece(w, chunk, func(tile int) part {
			switch {
			case chunk.sent[tile]:
				return whole
			case chunk.flags[tile].roofOnly():
				return roofOnly
			}
			return nothing
		})
		if err != nil {
			return nil, err
		}
		if ok {
			w.Pieces = append(w.Pieces, placed)
		}
	}
	if err := c.cutRooms(w); err != nil {
		return nil, err
	}
	c.finish()
	w.Report = c.report
	return w, nil
}

func compareChunks(a, b *chunk) int {
	return cmp.Or(cmp.Compare(a.key.plane, b.key.plane), cmp.Compare(a.key.layer, b.key.layer),
		cmp.Compare(a.key.cx, b.key.cx), cmp.Compare(a.key.cy, b.key.cy))
}

// part is how much of a tile a piece holds.
type part int

const (
	nothing part = iota
	// roofOnly: the roof of a place that is left out, with the tile's height
	// and zone, as a roof over nothing has them. It is seen from outside,
	// and a hole in it would show that the place is there.
	roofOnly
	whole
)

// cutRooms gives each hidden room pieces of its own: its tiles and what is
// seen from them.
func (c *cutter) cutRooms(w *World) error {
	return c.grid.eachRoom(func(r room) error {
		id := uint32(len(w.Rooms) + 1)
		found := Room{First: c.tile(r.tiles[0]), Tiles: len(r.tiles), Open: r.open}
		for _, chunk := range slices.SortedFunc(maps.Keys(r.chunks), compareChunks) {
			placed, ok, err := c.piece(w, chunk, func(tile int) part {
				if chunk.room[tile] == id {
					return whole
				}
				return nothing
			})
			if err != nil {
				return err
			}
			if ok {
				found.Pieces = append(found.Pieces, placed)
			}
		}
		w.Rooms = append(w.Rooms, found)
		return nil
	})
}

// piece makes a piece of the chosen parts of a chunk's tiles, and returns
// false if that leaves nothing. Everything in it comes from those tiles, so
// a tile that is left out is just like one that is empty.
func (c *cutter) piece(w *World, from *chunk, choose func(tile int) part) (Placed, bool, error) {
	in := c.content[from.key]
	p := &Piece{ChunkSize: chunkSize, Heights: make([]int32, cells), ZoneGrid: make([]uint32, cells)}
	looks, zones := map[uint32]uint32{}, map[uint32]uint32{}
	look := func(index uint32) uint32 {
		to, ok := looks[index]
		if !ok {
			to = uint32(len(p.Looks))
			looks[index] = to
			p.Looks = append(p.Looks, c.looks[index])
		}
		return to
	}
	parts := [cells]part{}
	for tile := range parts {
		parts[tile] = choose(tile)
	}
	filled := [cells]bool{}
	for _, grid := range in.ground {
		out := make([]uint32, cells)
		for tile, cell := range grid {
			if cell != 0 && parts[tile] == whole {
				out[tile] = look(cell-1) + 1
				filled[tile] = true
			}
		}
		p.Ground = append(p.Ground, out)
	}
	for _, thing := range in.things {
		if parts[thing.tile] == whole || parts[thing.tile] == roofOnly && c.looks[thing.look].Roof {
			p.Things = append(p.Things, Thing{Tile: thing.tile, Look: look(thing.look), Z: thing.z})
			filled[thing.tile] = true
		}
	}
	empty := true
	for tile := range filled {
		if !filled[tile] {
			continue
		}
		empty = false
		p.Heights[tile] = in.heights[tile]
		if zone := in.zones[tile]; zone != 0 {
			if zones[zone] == 0 {
				p.Zones = append(p.Zones, c.zones[zone-1])
				zones[zone] = uint32(len(p.Zones))
			}
			p.ZoneGrid[tile] = zones[zone]
		}
	}
	if empty {
		return Placed{}, false, nil
	}
	data, err := p.Encode()
	if err != nil {
		return Placed{}, false, fmt.Errorf("pieces: %s, layer %d, chunk %d,%d: %w",
			c.planes[from.key.plane], from.key.layer, from.key.cx, from.key.cy, err)
	}
	name := NameOf(data)
	w.data[name] = data
	return Placed{Position{c.planes[from.key.plane], from.key.layer, from.key.cx, from.key.cy}, name}, true, nil
}

// finish completes the report.
func (c *cutter) finish() {
	r := &c.report
	for _, chunk := range c.grid.chunks {
		for tile, f := range chunk.flags {
			if f.walkable() {
				r.Walkable++
			}
			if chunk.region[tile] == regionOrdinary {
				r.Reached++
			}
			if f&hasPassage != 0 {
				r.Passages++
			}
			if f&isShown != 0 && !chunk.sent[tile] && chunk.room[tile] == 0 {
				r.LeftOut++
			}
			p := chunk.key.place(tile)
			if f&hasPassage != 0 && !chunk.sent[tile] && chunk.room[tile] == 0 {
				r.Gaps = append(r.Gaps, c.tile(p))
			}
			links := c.grid.links[p]
			if len(links) > 0 && (!f.walkable() || slices.ContainsFunc(links, func(to place) bool { return !c.grid.flags(to).walkable() })) {
				r.BlockedExits = append(r.BlockedExits, c.tile(p))
			}
		}
	}
	c.grid.holes(func(p place) { r.Holes = append(r.Holes, c.tile(p)) })
	c.telltales()
}

// telltales finds the passages in ordinary pieces whose tile is like none
// that holds an ordinary wall.
func (c *cutter) telltales() {
	alike := map[string]bool{}
	var key []byte
	tiles := func(want flag, visit func(place)) {
		for _, chunk := range c.grid.chunks {
			in, next := c.content[chunk.key], 0
			for tile, f := range chunk.flags {
				first := next
				for next < len(in.things) && int(in.things[next].tile) == tile {
					next++
				}
				if !chunk.sent[tile] || f&(hasPassage|hasSquare) != want {
					continue
				}
				key = binary.AppendUvarint(key[:0], uint64(in.zones[tile]))
				for _, grid := range in.ground {
					key = binary.AppendUvarint(key, uint64(grid[tile]))
				}
				for _, thing := range in.things[first:next] {
					key = binary.AppendUvarint(key, uint64(thing.look))
					key = binary.AppendVarint(key, int64(thing.z))
				}
				visit(chunk.key.place(tile))
			}
		}
	}
	add := func(place) { alike[string(key)] = false }
	tiles(hasPassage, add)
	tiles(hasPassage|hasSquare, add)
	tiles(hasSquare, func(place) {
		if _, ok := alike[string(key)]; ok {
			alike[string(key)] = true
		}
	})
	report := func(p place) {
		if !alike[string(key)] {
			c.report.Telltales = append(c.report.Telltales, c.tile(p))
		}
	}
	tiles(hasPassage, report)
	tiles(hasPassage|hasSquare, report)
}
