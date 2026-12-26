# Music for the tests of ATRAC3

Both pieces are random bits that follow the format, written by a program of our own. Nothing is
from a game.

- `shared.at3`: blocks of 192 bytes whose sides share what they have in common, with a loop.
- `apart.at3`: blocks of 384 bytes with two sides on their own.
- `*.samples`: what FFmpeg makes of them, every 61st pair of samples, from the very first one on.

FFmpeg differs from us right at the beginning of a block of `shared.at3`: while the volumes of
the sides change, it takes the left side to the volume of the right one, even if they are the
same as before. The test leaves these samples out.
