// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Package products checks, in tests, that code gives the same results on every
// processor. Go may join a product and a sum into one operation that rounds
// once, and does so on ARM. JavaScript never does. Converting the product,
// float64(a * b), prevents it.
package products

import (
	"go/ast"
	"go/importer"
	"go/parser"
	"go/token"
	"go/types"
	"testing"
)

// Check fails the test where a product of floats in the package's files is not
// converted by itself, or where there are fewer than atLeast products, which
// would mean that the check no longer finds them.
func Check(t *testing.T, packageName string, atLeast int, names ...string) {
	t.Helper()
	files := token.NewFileSet()
	var parsed []*ast.File
	for _, name := range names {
		file, err := parser.ParseFile(files, name, nil, 0)
		if err != nil {
			t.Fatal(err)
		}
		parsed = append(parsed, file)
	}
	info := types.Info{Types: map[ast.Expr]types.TypeAndValue{}}
	config := types.Config{Importer: importer.ForCompiler(files, "source", nil)}
	if _, err := config.Check(packageName, files, parsed, &info); err != nil {
		t.Fatal(err)
	}
	isFloat := func(expression ast.Expr) bool {
		of := info.Types[expression]
		basic, ok := of.Type.Underlying().(*types.Basic)
		return ok && of.Value == nil && basic.Info()&types.IsFloat != 0
	}
	converted := map[ast.Expr]bool{}
	count := 0
	for _, file := range parsed {
		ast.Inspect(file, func(node ast.Node) bool {
			switch node := node.(type) {
			case *ast.CallExpr:
				if name, ok := node.Fun.(*ast.Ident); ok && name.Name == "float64" {
					converted[node.Args[0]] = true
				}
			case *ast.BinaryExpr:
				if node.Op == token.MUL && isFloat(node) {
					count++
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
	if count < atLeast {
		t.Errorf("found only %d products", count)
	}
}
