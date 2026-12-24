// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package twpiece

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"maps"
	"math"
	"slices"
	"strings"
)

// RulesFormat is the format value of a rules document.
const RulesFormat = "tilewright.piece-rules/1"

// Rules say what of a game's pack may be sent, and what its objects mean
// for walking and sight. docs/spec/PIECE.md section 4 describes them.
//
// A field is named by its path, such as "image" or "light.strength". What
// an object does not set comes from its definition, then from the
// definitions that one inherits from, then from Defaults.
type Rules struct {
	Format string `json:"format"`
	// Inherits is the field in which a definition names the one it takes
	// other fields from, or "".
	Inherits string `json:"inherits,omitempty"`
	// Kind is the field that reports count objects by, or "". It decides
	// nothing.
	Kind string `json:"kind,omitempty"`
	// LayerField is the field in which a definition names its render
	// layer, or "".
	LayerField string `json:"layer_field,omitempty"`
	// Defaults are what missing fields mean. A field that has its default
	// value is not sent.
	Defaults map[string]Value `json:"defaults,omitempty"`
	// Starts are the tiles where people begin.
	Starts []Tile `json:"starts"`
	// Show lists what is sent. The first rule that matches counts, and what
	// none matches stays out.
	Show []Show `json:"show"`
	// Bodies says what blocks the way, sent or not. The first that matches
	// counts, and what none matches blocks nothing.
	Bodies []BodyRule `json:"bodies,omitempty"`
	// Opaque things stop sight.
	Opaque []Condition `json:"opaque,omitempty"`
	// Ground lists objects one can stand on. Ground layers always are
	// ground.
	Ground []Condition `json:"ground,omitempty"`
	// Doors can be opened, so people pass, whatever body they have.
	Doors []Condition `json:"doors,omitempty"`
	// Passages look like walls and let people pass. They are sent as if
	// they filled their tile.
	Passages []Condition `json:"passages,omitempty"`
	// HiddenExits lead somewhere, but nobody sees them.
	HiddenExits []Condition `json:"hidden_exits,omitempty"`
	// Roofs cover what is below them.
	Roofs []Condition `json:"roofs,omitempty"`
	Zones ZoneRules   `json:"zones"`
}

// Tile is a tile of a pack.
type Tile struct {
	Plane string `json:"plane"`
	Layer int32  `json:"layer"`
	X     int64  `json:"x"`
	Y     int64  `json:"y"`
}

// Show is a rule for what is sent.
type Show struct {
	When Condition `json:"when"`
	// Tag is a word sent with it, such as "door", or "".
	Tag string `json:"tag,omitempty"`
	// Fields are the fields sent with it.
	Fields []string `json:"fields"`
}

// BodyRule gives things a body: "none", "square" or "round".
type BodyRule struct {
	When Condition `json:"when"`
	Is   string    `json:"is"`
}

// ZoneRules are the rules for zones, whose fields are the effective
// properties of FORMAT.md section 8.
type ZoneRules struct {
	// Fields are the properties sent.
	Fields []string `json:"fields,omitempty"`
	// OpenSky zones have the sky above them, where no ground or roof lies
	// between.
	OpenSky []Condition `json:"open_sky,omitempty"`
}

// Condition matches what has one of the listed values in every named field.
// A field that holds a list matches if one of its items is listed. A
// missing field without a default has the value nil.
type Condition map[string]Values

// Values is a value or a list of them.
type Values []Value

// UnmarshalJSON reads a value or a list of values.
func (v *Values) UnmarshalJSON(data []byte) error {
	if len(data) == 0 || data[0] != '[' {
		value, err := scalar(data)
		*v = Values{value}
		return err
	}
	var items []json.RawMessage
	if err := json.Unmarshal(data, &items); err != nil {
		return err
	}
	*v = Values{}
	for _, item := range items {
		value, err := scalar(item)
		if err != nil {
			return err
		}
		*v = append(*v, value)
	}
	return nil
}

// scalar reads null, a boolean, a number or a string.
func scalar(data []byte) (Value, error) {
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.UseNumber()
	var value any
	if err := decoder.Decode(&value); err != nil {
		return nil, err
	}
	return normal(value)
}

// normal is a JSON value as a Value; nil stays nil.
func normal(value any) (Value, error) {
	switch value := value.(type) {
	case nil, bool, string:
		return value, nil
	case int64:
		return number(float64(value)), nil
	case float64:
		return number(value), nil
	case json.Number:
		if whole, err := value.Int64(); err == nil && whole <= maxInteger && whole >= -maxInteger {
			return whole, nil
		}
		f, err := value.Float64()
		if err != nil {
			return nil, err
		}
		return number(f), nil
	}
	return nil, errors.New("a value must be null, a boolean, a number or a string")
}

// number is a whole number as int64 and any other as float64, so that 2 and
// 2.0 are one value.
func number(value float64) Value {
	if value == math.Trunc(value) && math.Abs(value) <= maxInteger {
		return int64(value)
	}
	return value
}

// ParseRules reads a rules document, strict JSON, and checks it.
func ParseRules(document []byte) (*Rules, error) {
	decoder := json.NewDecoder(bytes.NewReader(document))
	decoder.DisallowUnknownFields()
	decoder.UseNumber()
	rules := &Rules{}
	if err := decoder.Decode(rules); err != nil {
		return nil, fmt.Errorf("piece rules: %w", err)
	}
	if _, err := decoder.Token(); !errors.Is(err, io.EOF) {
		return nil, errors.New("piece rules: something follows the document")
	}
	for path, value := range rules.Defaults {
		value, err := normal(value)
		if err != nil {
			return nil, fmt.Errorf("piece rules: default of %s: %w", path, err)
		}
		rules.Defaults[path] = value
	}
	if err := rules.check(); err != nil {
		return nil, fmt.Errorf("piece rules: %w", err)
	}
	return rules, nil
}

func (r *Rules) check() error {
	if r.Format != RulesFormat {
		return fmt.Errorf("format is not %s", RulesFormat)
	}
	if len(r.Starts) == 0 {
		return errors.New("starts names no tile")
	}
	for _, show := range r.Show {
		if len(show.Fields) > MaxFields {
			return fmt.Errorf("a show rule has more than %d fields", MaxFields)
		}
	}
	for _, body := range r.Bodies {
		if _, ok := bodies[body.Is]; !ok {
			return fmt.Errorf("unknown body %q", body.Is)
		}
	}
	for _, path := range slices.Concat(r.objectPaths(), r.zonePaths()) {
		if path == "" || slices.Contains(strings.Split(path, "."), "") {
			return fmt.Errorf("%q is not the path of a field", path)
		}
	}
	return nil
}

var bodies = map[string]Body{"none": BodyNone, "square": BodySquare, "round": BodyRound}

// objectPaths are the fields of objects that the rules name, each once.
func (r *Rules) objectPaths() []string {
	paths := slices.Collect(maps.Keys(r.Defaults))
	for _, path := range []string{r.Kind, r.LayerField} {
		if path != "" {
			paths = append(paths, path)
		}
	}
	condition := func(conditions ...Condition) {
		for _, c := range conditions {
			paths = slices.AppendSeq(paths, maps.Keys(c))
		}
	}
	for _, show := range r.Show {
		condition(show.When)
		paths = append(paths, show.Fields...)
	}
	for _, body := range r.Bodies {
		condition(body.When)
	}
	for _, list := range [][]Condition{r.Opaque, r.Ground, r.Doors, r.Passages, r.HiddenExits, r.Roofs} {
		condition(list...)
	}
	slices.Sort(paths)
	return slices.Compact(paths)
}

func (r *Rules) zonePaths() []string {
	paths := slices.Clone(r.Zones.Fields)
	for _, c := range r.Zones.OpenSky {
		paths = slices.AppendSeq(paths, maps.Keys(c))
	}
	slices.Sort(paths)
	return slices.Compact(paths)
}
