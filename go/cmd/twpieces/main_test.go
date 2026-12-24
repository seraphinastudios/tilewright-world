// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

package main

import (
	"bytes"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/seraphinastudios/tilewright-world/go/twpiece"
)

const (
	rulesFile = "../../../fixtures/pieces/rules.json"
	packFile  = "../../../fixtures/pieces/secrets.twpack"
)

func TestRun(t *testing.T) {
	directory := filepath.Join(t.TempDir(), "pieces")
	var out bytes.Buffer
	if err := run(t.Context(), []string{"-rules", rulesFile, "-out", directory, packFile}, &out, io.Discard); err != nil {
		t.Fatal(err)
	}
	for _, line := range []string{
		"ordinary pieces: 4 places, 4 different",
		"hidden rooms: 5, with 47 tiles to stand on",
		"at town,0,10,2: 20 tiles, 1 pieces",
		"at town,-1,10,7: 1 tiles, 1 pieces, can be seen from outside",
		"  treasure: 0 of 2",
	} {
		if !strings.Contains(out.String(), line+"\n") {
			t.Errorf("no line that ends in %q in\n%s", line, out.String())
		}
	}
	if strings.Count(out.String(), "warning") != 2 || strings.Count(out.String(), "or leads to one") != 2 {
		t.Errorf("other warnings than those of the ledge in\n%s", out.String())
	}
	data, err := os.ReadFile(filepath.Join(directory, "index.json"))
	if err != nil {
		t.Fatal(err)
	}
	var contents index
	if err := json.Unmarshal(data, &contents); err != nil {
		t.Fatal(err)
	}
	if len(contents.Pieces) != 4 || len(contents.Rooms) != 5 {
		t.Fatalf("the index has %d pieces and %d rooms", len(contents.Pieces), len(contents.Rooms))
	}
	for _, piece := range append(contents.Pieces, contents.Rooms[0].Pieces...) {
		data, err := os.ReadFile(filepath.Join(directory, piece.Name))
		if err != nil {
			t.Fatal(err)
		}
		if got := twpiece.NameOf(data).String(); got != piece.Name {
			t.Errorf("piece %s holds the data of %s", piece.Name, got)
		}
	}
	// It writes to a new directory only.
	if err := run(t.Context(), []string{"-rules", rulesFile, "-out", directory, packFile}, io.Discard, io.Discard); err == nil {
		t.Error("wrote to a directory that was there")
	}
}

func TestNear(t *testing.T) {
	var out bytes.Buffer
	if err := run(t.Context(), []string{"-rules", rulesFile, "-near", "vault,0,0,0", packFile}, &out, io.Discard); err != nil {
		t.Fatal(err)
	}
	for _, line := range []string{"ordinary pieces: none\n", "hidden rooms: 1, with 12 tiles to stand on\n"} {
		if !strings.Contains(out.String(), line) {
			t.Errorf("no %q in\n%s", line, out.String())
		}
	}
}

func TestRefuses(t *testing.T) {
	for _, arguments := range [][]string{
		{},
		{packFile},
		{"-rules", rulesFile},
		{"-rules", rulesFile, "-near", "town", packFile},
		{"-rules", rulesFile, "-near", "town,x,0,0", packFile},
		{"-rules", "missing.json", packFile},
		{"-rules", packFile, packFile},
		{"-rules", rulesFile, rulesFile},
		{"-no-such-flag"},
	} {
		if err := run(t.Context(), arguments, io.Discard, io.Discard); err == nil {
			t.Errorf("%q: accepted", arguments)
		}
	}
}
