# Local book names in spoken Scripture search

Spoken reference suggestions always display the name and text in the active
edition. Try a full local title first. For example, with a Spanish edition
open, the English phrase `Second Timothy chapter two verse one` can suggest
`2 Timoteo 2:1`. This uses the active edition only. A suggested passage
still requires review.

The lookup recognizes 66 OSIS identifiers, their English titles in
`src/library/scripture.rs`, and common French, Spanish, Portuguese, German,
Italian, Dutch and Norwegian titles in [books.txt](books.txt). These are
book names only. No verse text or edition is bundled. An edition's actual
book order is irrelevant.

1. Prefer the complete local title. Recognize spoken ordinal numbers and
   Roman prefixes I, II and III. Custom local titles continue to work.
2. For titles in the table, allow unambiguous Latin spellings with omitted
   accents. Very short names keep their accents.
3. Match a different language or OSIS ID only when exactly one book in the
   active edition corresponds to that ID. For example, if an edition
   contains both `Jean` and `Juan`, the English name `John` cannot choose
   between them. Even if only one contains the spoken verse, type the
   local name.
4. Check the actual chapter and requested verses. A missing verse in a
   range, an unknown numbered book or a duplicate passage blocks that
   suggestion.

This is a finite title list. Regional alternative titles, arbitrary short
abbreviations, quoted text and phonetic approximations may require typing
the local name. The table is independent of the interface language.

## Rehearsal

In the isolated 1600×900 Xvfb environment used by `scripts/desktop-test.sh`,
run the following command.

```sh
/usr/bin/python3 src/scripture/spoken/desktop.py "$OUT" target/debug/freeshow-gpui
```

The script creates a temporary local edition with invented labels, uses the
real caption and Scripture inputs, and compares the audience pixels during
both private reviews. It explicitly presents a two-verse selection and
checks the actual screen text before and after advancing. It also checks
that the draft was absent from saved JSON. It uses no speech device,
clipboard or external service.
