// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package twpiece

import (
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"errors"
	"fmt"
	"math"
	"slices"
	"unicode/utf8"
)

// Limits of a piece (docs/spec/PIECE.md section 3).
const (
	// MaxPieceBytes is the longest piece.
	MaxPieceBytes = 1 << 20
	// MaxStrings, MaxLooks, MaxZones and MaxThings bound its lists.
	MaxStrings = 1 << 16
	MaxLooks   = 1 << 16
	MaxZones   = 1 << 16
	MaxThings  = 1 << 18
	// MaxStringBytes is the longest string.
	MaxStringBytes = 1024
	// MaxFields is the most fields a look or zone has.
	MaxFields = 64
	// MaxGroundLayers is the most ground layers.
	MaxGroundLayers = 8

	maxInteger = 1<<53 - 1
	magic      = "TWPC"
	version    = 1
)

// Name names a piece after its content: the first 16 bytes of the SHA-256
// of its data.
type Name [16]byte

// NameOf is the name of a piece's data.
func NameOf(data []byte) Name {
	sum := sha256.Sum256(data)
	return Name(sum[:16])
}

// String is the name in lowercase hex, 32 digits.
func (n Name) String() string { return hex.EncodeToString(n[:]) }

// Body is how much of its tile a thing blocks.
type Body uint8

// Bodies.
const (
	// BodyNone blocks nothing.
	BodyNone Body = 0
	// BodySquare fills the tile.
	BodySquare Body = 1
	// BodyRound is a circle in the middle of the tile. How wide it is is
	// the game's rule.
	BodyRound Body = 2
)

// Value is a field's value: a bool, an int64 within ±(2^53-1), a finite
// float64 that is not a whole number in that range, or a string.
type Value any

// Look is what a cell of ground or a thing is like. Equal ones are stored
// once.
type Look struct {
	// Tag is the word the game's rules give it, or "".
	Tag string
	// Layer is the name of its render layer, or "" when it has none.
	Layer    string
	SubLayer int16
	Body     Body
	// Opaque: it stops sight.
	Opaque bool
	// Roof: it covers what is below it.
	Roof bool
	// OwnLayerOnly: it is drawn only for a viewer on its layer.
	OwnLayerOnly bool
	Fields       map[string]Value
}

// Thing is an object of a piece.
type Thing struct {
	// Tile is y * ChunkSize + x.
	Tile uint16
	// Look is an index into Looks.
	Look uint32
	// Z is the height above the tile's ground.
	Z int32
}

// Piece is a decoded piece. Grids are row by row, y then x.
type Piece struct {
	ChunkSize uint8
	// Zones holds the fields of the zones the piece has.
	Zones []map[string]Value
	Looks []Look
	// Ground holds a grid for each ground layer: an index into Looks plus
	// one, or 0 for none.
	Ground [][]uint32
	// Heights holds the height of each tile's ground.
	Heights []int32
	// ZoneGrid holds each tile's index into Zones plus one, or 0.
	ZoneGrid []uint32
	// Things are ordered by tile, and on one tile from the bottom up.
	Things []Thing
}

const (
	valueFalse    = 0
	valueTrue     = 1
	valuePositive = 2
	valueNegative = 3
	valueNumber   = 4
	valueString   = 5

	lookBody         = 3
	lookOpaque       = 4
	lookRoof         = 8
	lookOwnLayerOnly = 16
	lookFlags        = lookBody | lookOpaque | lookRoof | lookOwnLayerOnly
)

// Encode returns the piece's data. The same piece always gives the same
// bytes.
func (p *Piece) Encode() ([]byte, error) {
	cells := int(p.ChunkSize) * int(p.ChunkSize)
	if cells == 0 || len(p.Ground) > MaxGroundLayers || len(p.Heights) != cells || len(p.ZoneGrid) != cells {
		return nil, errors.New("piece: grids do not fit the chunk size")
	}
	if len(p.Zones) > MaxZones || len(p.Looks) > MaxLooks || len(p.Things) > MaxThings {
		return nil, errors.New("piece: too many zones, looks or things")
	}
	e := encoder{strings: map[string]uint64{}}
	if err := e.collect(p); err != nil {
		return nil, err
	}
	e.out = append(e.out, magic...)
	e.out = append(e.out, version, p.ChunkSize, uint8(len(p.Ground)))
	e.count(len(e.sorted))
	for _, text := range e.sorted {
		e.count(len(text))
		e.out = append(e.out, text...)
	}
	e.count(len(p.Zones))
	for _, zone := range p.Zones {
		if err := e.fields(zone); err != nil {
			return nil, err
		}
	}
	e.count(len(p.Looks))
	for i := range p.Looks {
		if err := e.look(&p.Looks[i]); err != nil {
			return nil, err
		}
	}
	for _, grid := range p.Ground {
		if len(grid) != cells {
			return nil, errors.New("piece: grids do not fit the chunk size")
		}
		if err := e.grid(grid, len(p.Looks)); err != nil {
			return nil, err
		}
	}
	for _, height := range p.Heights {
		e.signed(height)
	}
	if err := e.grid(p.ZoneGrid, len(p.Zones)); err != nil {
		return nil, err
	}
	e.count(len(p.Things))
	tile := 0
	for _, thing := range p.Things {
		if int(thing.Tile) < tile || int(thing.Tile) >= cells || int(thing.Look) >= len(p.Looks) {
			return nil, errors.New("piece: a thing is out of order, or its tile or look out of range")
		}
		e.count(int(thing.Tile) - tile)
		tile = int(thing.Tile)
		e.unsigned(uint64(thing.Look))
		e.signed(thing.Z)
	}
	if len(e.out) > MaxPieceBytes {
		return nil, fmt.Errorf("piece: longer than %d bytes", MaxPieceBytes)
	}
	return e.out, nil
}

type encoder struct {
	out     []byte
	strings map[string]uint64
	sorted  []string
}

// collect numbers the strings of the piece, in byte order.
func (e *encoder) collect(p *Piece) error {
	add := func(text string) { e.strings[text] = 0 }
	fields := func(fields map[string]Value) {
		for name, value := range fields {
			add(name)
			if text, ok := value.(string); ok {
				add(text)
			}
		}
	}
	for _, zone := range p.Zones {
		fields(zone)
	}
	for i := range p.Looks {
		look := &p.Looks[i]
		if look.Tag != "" {
			add(look.Tag)
		}
		if look.Layer != "" {
			add(look.Layer)
		}
		fields(look.Fields)
	}
	if len(e.strings) > MaxStrings {
		return errors.New("piece: too many strings")
	}
	for text := range e.strings {
		if len(text) > MaxStringBytes || !utf8.ValidString(text) {
			return errors.New("piece: a string is too long or not UTF-8")
		}
		e.sorted = append(e.sorted, text)
	}
	slices.Sort(e.sorted)
	for i, text := range e.sorted {
		e.strings[text] = uint64(i)
	}
	return nil
}

func (e *encoder) unsigned(value uint64) { e.out = binary.AppendUvarint(e.out, value) }
func (e *encoder) count(value int)       { e.unsigned(uint64(value)) }
func (e *encoder) signed(value int32)    { e.unsigned(uint64(uint32(value<<1) ^ uint32(value>>31))) }

func (e *encoder) grid(grid []uint32, limit int) error {
	for _, cell := range grid {
		if int(cell) > limit {
			return errors.New("piece: a grid cell is out of range")
		}
		e.unsigned(uint64(cell))
	}
	return nil
}

// optional is a string's index plus one, or 0 for "".
func (e *encoder) optional(text string) {
	if text == "" {
		e.unsigned(0)
		return
	}
	e.unsigned(e.strings[text] + 1)
}

func (e *encoder) look(look *Look) error {
	if look.Body > BodyRound {
		return errors.New("piece: unknown body")
	}
	e.optional(look.Tag)
	e.optional(look.Layer)
	e.signed(int32(look.SubLayer))
	flags := uint8(look.Body)
	if look.Opaque {
		flags |= lookOpaque
	}
	if look.Roof {
		flags |= lookRoof
	}
	if look.OwnLayerOnly {
		flags |= lookOwnLayerOnly
	}
	e.out = append(e.out, flags)
	return e.fields(look.Fields)
}

func (e *encoder) fields(fields map[string]Value) error {
	if len(fields) > MaxFields {
		return errors.New("piece: too many fields")
	}
	names := make([]string, 0, len(fields))
	for name := range fields {
		names = append(names, name)
	}
	slices.Sort(names)
	e.count(len(names))
	for _, name := range names {
		if name == "" {
			return errors.New("piece: a field has no name")
		}
		e.unsigned(e.strings[name])
		switch value := fields[name].(type) {
		case bool:
			if value {
				e.out = append(e.out, valueTrue)
			} else {
				e.out = append(e.out, valueFalse)
			}
		case int64:
			switch {
			case value > maxInteger || value < -maxInteger:
				return fmt.Errorf("piece: field %s is out of range", name)
			case value < 0:
				e.out = append(e.out, valueNegative)
				e.unsigned(uint64(-value))
			default:
				e.out = append(e.out, valuePositive)
				e.unsigned(uint64(value))
			}
		case float64:
			if !fractional(value) {
				return fmt.Errorf("piece: field %s is not a finite number, or a whole one", name)
			}
			e.out = append(e.out, valueNumber)
			e.out = binary.LittleEndian.AppendUint64(e.out, math.Float64bits(value))
		case string:
			e.out = append(e.out, valueString)
			e.unsigned(e.strings[value])
		default:
			return fmt.Errorf("piece: field %s has a value of type %T", name, value)
		}
	}
	return nil
}

// fractional reports whether a number is finite and cannot be written as an
// integer.
func fractional(value float64) bool {
	return !math.IsNaN(value) && !math.IsInf(value, 0) &&
		(value != math.Trunc(value) || math.Abs(value) > maxInteger)
}

// Decode reads a piece's data. It accepts only what docs/spec/PIECE.md
// allows, and takes memory in proportion to the data.
func Decode(data []byte) (*Piece, error) {
	if len(data) > MaxPieceBytes {
		return nil, fmt.Errorf("piece: longer than %d bytes", MaxPieceBytes)
	}
	d := &decoder{data: data}
	p := d.piece()
	if d.err != nil {
		return nil, d.err
	}
	return p, nil
}

// decoder reads values one by one. After the first error it reads zeros.
type decoder struct {
	data    []byte
	strings []string
	err     error
}

func (d *decoder) fail(reason string) {
	if d.err == nil {
		d.err = errors.New("piece: " + reason)
	}
	d.data = nil
}

func (d *decoder) take(count int) []byte {
	if count > len(d.data) {
		d.fail("ends early")
		return make([]byte, min(count, 8))
	}
	taken := d.data[:count]
	d.data = d.data[count:]
	return taken
}

// unsigned reads a number up to limit, in as few bytes as it takes.
func (d *decoder) unsigned(limit uint64) uint64 {
	value, length := binary.Uvarint(d.data)
	switch {
	case length == 0:
		d.fail("ends early")
		return 0
	case length < 0 || value > limit:
		d.fail("a number is out of range")
		return 0
	case length > 1 && d.data[length-1] == 0:
		d.fail("a number is longer than it needs to be")
		return 0
	}
	d.data = d.data[length:]
	return value
}

func (d *decoder) signed() int32 {
	value := uint32(d.unsigned(math.MaxUint32))
	return int32(value>>1) ^ -int32(value&1)
}

// count reads how many items follow, each of at least size bytes.
func (d *decoder) count(limit, size int) int {
	count := int(d.unsigned(uint64(limit)))
	if count*size > len(d.data) {
		d.fail("ends early")
		return 0
	}
	return count
}

// index reads a number below length.
func (d *decoder) index(length int) uint32 {
	if length == 0 {
		d.fail("a number is out of range")
		return 0
	}
	return uint32(d.unsigned(uint64(length - 1)))
}

func (d *decoder) text() string {
	index := d.index(len(d.strings))
	if d.err != nil {
		return ""
	}
	return d.strings[index]
}

func (d *decoder) optional() string {
	index := d.unsigned(uint64(len(d.strings)))
	if index == 0 {
		return ""
	}
	if d.strings[index-1] == "" {
		d.fail("an empty name")
	}
	return d.strings[index-1]
}

func (d *decoder) piece() *Piece {
	if string(d.take(len(magic))) != magic || d.take(1)[0] != version {
		d.fail("not a piece of version 1")
		return nil
	}
	p := &Piece{ChunkSize: d.take(1)[0]}
	ground := int(d.take(1)[0])
	if p.ChunkSize == 0 || ground > MaxGroundLayers {
		d.fail("chunk size or ground layers out of range")
		return nil
	}
	d.strings = make([]string, d.count(MaxStrings, 1))
	for i := range d.strings {
		text := string(d.take(int(d.unsigned(MaxStringBytes))))
		if !utf8.ValidString(text) {
			d.fail("a string is not UTF-8")
		}
		if i > 0 && d.err == nil && d.strings[i-1] >= text {
			d.fail("strings are not in order")
		}
		d.strings[i] = text
	}
	p.Zones = make([]map[string]Value, d.count(MaxZones, 1))
	for i := range p.Zones {
		p.Zones[i] = d.fields()
	}
	const lookBytes = 5
	p.Looks = make([]Look, d.count(MaxLooks, lookBytes))
	for i := range p.Looks {
		p.Looks[i] = d.look()
	}
	cells := int(p.ChunkSize) * int(p.ChunkSize)
	if len(d.data) < cells*(ground+2)+1 {
		d.fail("ends early")
		return nil
	}
	p.Ground = make([][]uint32, ground)
	for i := range p.Ground {
		p.Ground[i] = d.grid(cells, len(p.Looks))
	}
	p.Heights = make([]int32, cells)
	for i := range p.Heights {
		p.Heights[i] = d.signed()
	}
	p.ZoneGrid = d.grid(cells, len(p.Zones))
	const thingBytes = 3
	p.Things = make([]Thing, d.count(MaxThings, thingBytes))
	tile := uint64(0)
	for i := range p.Things {
		tile += d.unsigned(uint64(cells-1) - tile)
		p.Things[i] = Thing{Tile: uint16(tile), Look: d.index(len(p.Looks)), Z: d.signed()}
	}
	if len(d.data) != 0 {
		d.fail("something follows its end")
	}
	return p
}

func (d *decoder) grid(cells, limit int) []uint32 {
	grid := make([]uint32, cells)
	for i := range grid {
		grid[i] = uint32(d.unsigned(uint64(limit)))
	}
	return grid
}

func (d *decoder) look() Look {
	look := Look{Tag: d.optional(), Layer: d.optional()}
	subLayer := d.signed()
	if subLayer != int32(int16(subLayer)) {
		d.fail("a sub-layer is out of range")
	}
	look.SubLayer = int16(subLayer)
	flags := d.take(1)[0]
	if flags&^lookFlags != 0 || flags&lookBody > uint8(BodyRound) {
		d.fail("unknown flags of a look")
	}
	look.Body = Body(flags & lookBody)
	look.Opaque = flags&lookOpaque != 0
	look.Roof = flags&lookRoof != 0
	look.OwnLayerOnly = flags&lookOwnLayerOnly != 0
	look.Fields = d.fields()
	return look
}

func (d *decoder) fields() map[string]Value {
	count := d.count(MaxFields, 2)
	fields := make(map[string]Value, count)
	previous := ""
	for range count {
		name := d.text()
		if name <= previous && d.err == nil {
			d.fail("field names are empty or not in order")
		}
		previous = name
		switch d.take(1)[0] {
		case valueFalse:
			fields[name] = false
		case valueTrue:
			fields[name] = true
		case valuePositive:
			fields[name] = int64(d.unsigned(maxInteger))
		case valueNegative:
			value := int64(d.unsigned(maxInteger))
			if value == 0 {
				d.fail("a negative zero")
			}
			fields[name] = -value
		case valueNumber:
			value := math.Float64frombits(binary.LittleEndian.Uint64(d.take(8)))
			if !fractional(value) {
				d.fail("a number is not finite, or a whole one")
			}
			fields[name] = value
		case valueString:
			fields[name] = d.text()
		default:
			d.fail("an unknown kind of value")
		}
		if d.err != nil {
			return nil
		}
	}
	return fields
}
