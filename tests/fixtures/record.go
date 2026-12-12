// Run from a temporary copy of Neru at 7e4ad347a. See README.md.
package main

import (
	"fmt"
	"image"
	"strings"

	"github.com/y3owk1n/neru/internal/domain/bisect"
	"github.com/y3owk1n/neru/internal/domain/hint"
)

func main() {
	for _, direction := range []hint.LabelDirection{hint.LabelDirectionNormal, hint.LabelDirectionReverse} {
		for _, alphabet := range []string{"asdfghjkl", "abaC"} {
			g, err := hint.NewAlphabetGenerator(alphabet, direction)
			if err != nil {
				panic(err)
			}
			for _, n := range []int{1, 3, 4, 8, 9, 10, 17, 24, 27, 80, 81, 82, 116} {
				if n <= g.MaxHints() {
					fmt.Println("hint", direction.String(), alphabet, n, strings.Join(g.LabelsForTesting(n), ","))
				}
			}
		}
	}
	cuts := map[rune]bisect.Cut{
		'h': bisect.CutLeft, 'l': bisect.CutRight, 'j': bisect.CutDown, 'k': bisect.CutUp,
		'y': bisect.CutUpLeft, 'u': bisect.CutUpRight, 'b': bisect.CutDownLeft, 'n': bisect.CutDownRight,
	}
	for _, keys := range []string{"h", "j", "k", "l", "y", "u", "b", "n", "lnhuk", "jn---", "yybnlu", "hhhhhhhhhhhh-", "nnnnnnnnnnnnn--", "uh!b"} {
		r := bisect.NewRegion(image.Rect(0, 0, 1919, 1079))
		for _, k := range keys {
			switch k {
			case '-':
				r.Backtrack()
			case '!':
				r.Reset()
			default:
				r.Apply(cuts[k])
			}
		}
		c := r.Center()
		fmt.Println("bisect", keys, c.X, c.Y)
	}
}
