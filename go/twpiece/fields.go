// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package twpiece

import (
	"bytes"
	"encoding/json"
	"fmt"
	"slices"
	"strings"
)

// fieldSet holds the paths the rules name, so that an object needs only as
// many values as there are paths.
type fieldSet struct {
	paths []string
	rest  [][]string
	// byTop lists the paths that begin with a field.
	byTop    map[string][]int
	defaults values
	// found: something in the pack sets the path.
	found []bool
}

// values holds a value for each path; nil is a missing one.
type values []Value

// compound stands for a list, or an object where a value was expected. It
// cannot be sent. A condition matches a list that holds a value it lists.
type compound struct{ items Values }

func newFieldSet(paths []string, defaults map[string]Value) *fieldSet {
	f := &fieldSet{paths: paths, byTop: map[string][]int{}, defaults: make(values, len(paths)), found: make([]bool, len(paths))}
	for i, path := range paths {
		parts := strings.Split(path, ".")
		f.rest = append(f.rest, parts[1:])
		f.byTop[parts[0]] = append(f.byTop[parts[0]], i)
		f.defaults[i] = defaults[path]
	}
	return f
}

// unused lists the paths that nothing set, after a prefix.
func (f *fieldSet) unused(prefix string) []string {
	var out []string
	for i, found := range f.found {
		if !found {
			out = append(out, prefix+f.paths[i])
		}
	}
	return out
}

func (f *fieldSet) index(path string) int { return slices.Index(f.paths, path) }

func (f *fieldSet) get(v values, i int) Value {
	if v[i] == nil {
		return f.defaults[i]
	}
	return v[i]
}

// set overlays one field and its value, decoded JSON. A group changes only
// the fields it holds.
func (f *fieldSet) set(v values, name string, value any) error {
	for _, i := range f.byTop[name] {
		inner, ok := value, true
		for _, part := range f.rest[i] {
			group, isGroup := inner.(map[string]any)
			if !isGroup {
				inner = nil
				break
			}
			if inner, ok = group[part]; !ok {
				break
			}
		}
		if !ok {
			continue
		}
		switch inner := inner.(type) {
		case map[string]any:
			v[i] = &compound{}
		case []any:
			list := &compound{}
			for _, item := range inner {
				if value, err := normal(item); err == nil {
					list.items = append(list.items, value)
				}
			}
			v[i] = list
		default:
			value, err := normal(inner)
			if err != nil {
				return fmt.Errorf("field %s: %w", f.paths[i], err)
			}
			v[i] = value
		}
		f.found[i] = f.found[i] || v[i] != nil
	}
	return nil
}

func parseJSON(text string) (any, error) {
	decoder := json.NewDecoder(bytes.NewReader([]byte(text)))
	decoder.UseNumber()
	var value any
	err := decoder.Decode(&value)
	return value, err
}

// condition is a compiled Condition.
type condition []test

type test struct {
	field  int
	values Values
}

func (f *fieldSet) compile(c Condition) condition {
	var out condition
	for i, path := range f.paths {
		if values, ok := c[path]; ok {
			out = append(out, test{i, values})
		}
	}
	return out
}

func (f *fieldSet) compileAll(list []Condition) []condition {
	var out []condition
	for _, c := range list {
		out = append(out, f.compile(c))
	}
	return out
}

func (f *fieldSet) match(c condition, v values) bool {
	for _, test := range c {
		value := f.get(v, test.field)
		if list, ok := value.(*compound); ok {
			if !slices.ContainsFunc(list.items, func(item Value) bool { return slices.Contains(test.values, item) }) {
				return false
			}
		} else if !slices.Contains(test.values, value) {
			return false
		}
	}
	return true
}

func (f *fieldSet) matchAny(list []condition, v values) bool {
	return slices.ContainsFunc(list, func(c condition) bool { return f.match(c, v) })
}

// pick returns the values of the fields to send, without missing ones and
// defaults.
func (f *fieldSet) pick(fields []int, v values) (map[string]Value, error) {
	picked := map[string]Value{}
	for _, i := range fields {
		value := v[i]
		if value == nil || value == f.defaults[i] {
			continue
		}
		if _, ok := value.(*compound); ok {
			return nil, fmt.Errorf("field %s is to be sent, but holds a list or an object", f.paths[i])
		}
		picked[f.paths[i]] = value
	}
	return picked, nil
}
