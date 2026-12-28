"""Writes src/codes.rt: the codewords that the encoder writes, and how many bits they take, from the same numbers as the decoder.

    python3 kodecs-aac/codes.py > kodecs-aac/src/codes.rt

The spectral books come from books.py, and the scalefactor book from the tables of src/bands.rt.
"""

import re
from pathlib import Path

from books import codewords, listed

# How many numbers a codeword has, how many values each takes, the least one, and whether signs follow it.
SHAPES = {book: shape for books, shape in [
    ((1, 2), (4, 3, -1, False)),
    ((3, 4), (4, 3, 0, True)),
    ((5, 6), (2, 9, -4, False)),
    ((7, 8), (2, 8, 0, True)),
    ((9, 10), (2, 13, 0, True)),
    ((11,), (2, 17, 0, True)),
] for book in books}


def digits(index, count, radix):
    return [index // radix**it % radix for it in reversed(range(count))]


def cost(book, numbers):
    """The bits of a codeword and its signs, or None if the book hasn't got the numbers."""
    _, radix, least, signs = SHAPES[book]
    index = 0
    for it in numbers:
        if not 0 <= it - least < radix:
            return None
        index = index * radix + it - least
    return len(codewords(book)[index]) + (signs and sum(it != 0 for it in numbers))


def lanes(books, count, radix, least):
    """For each group of numbers, 12 bits for each book."""
    rows = []
    for index in range(radix**count):
        numbers = [it + least for it in digits(index, count, radix)]
        bits = [cost(book, numbers if not SHAPES[book][3] else [abs(it) for it in numbers]) or 0 for book in books]
        rows.append(sum(it << 12 * at for at, it in enumerate(bits)))
    return rows


def table(name, kind, items, doc):
    print(f"\n/// {doc}\npub static {name}: [{kind}; {len(items)}] = [\n{listed(items)}\n];")


def scales():
    """The codeword of each difference of scalefactors, from -60 on."""
    text = (Path(__file__).parent / "src/bands.rt").read_text(encoding="utf-8")

    def numbers(name):
        return [int(it) for it in re.findall(r"-?\d+", re.search(rf"const {name}: .*? = \[(.*?)\];", text, re.S)[1])]

    levels, deltas = numbers("LEVELS"), numbers("DELTAS")
    words = [None] * 121
    for length, (first, count, base) in enumerate(zip(*[iter(levels)] * 3), 1):
        for at in range(count):
            words[deltas[base + at] + 60] = (first + at) << 5 | length
    return words


def main():
    starts, codes = [], []
    for book in SHAPES:
        starts.append(len(codes))
        words = codewords(book)
        codes += [int(words[it], 2) << 5 | len(words[it]) for it in range(len(words))]
    print("//! Made by codes.py.")
    table("STARTS", "u16", starts, "Where the codewords of each book from 1 on start in `CODES`.")
    table("CODES", "u32", codes, "Each codeword, above 5 bits that say how long it is.")
    table("SCALES", "u32", scales(), "The same for each difference of two scalefactors, from -60 on.")
    table("SIGNED_QUADS", "u64", lanes((1, 2, 3, 4), 4, 3, -1),
          "The bits of four numbers from -1 to 1 in books 1 to 4, with signs, in 12 bits each.")
    table("QUADS", "u64", lanes((3, 4), 4, 3, 0), "Those of four magnitudes up to 2 in books 3 and 4.")
    table("SIGNED_PAIRS", "u32", lanes((5, 6), 2, 9, -4), "Those of two numbers from -4 to 4 in books 5 and 6.")
    table("PAIRS", "u64", lanes((7, 8, 9, 10, 11), 2, 17, 0),
          "Those of two magnitudes up to 16 in books 7 to 11, or 0 for a book that hasn't got them. Escapes are extra.")


if __name__ == "__main__":
    main()
