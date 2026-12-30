The current folder holds a finished small 3D game, Crystal Run. Change it as follows and keep everything else as it is.

- A fourth crystal at (x -7, z 0). All four must be delivered to win, and the screen says `Crystals 0 / 4`.
- A gate closes the gap in the inner wall: a box at x -0.2 to 0.2, from z 2 to z 8, 2 high, in its own color. It blocks the player, the guard, the guard's view and shots.
- A switch: a flat plate 2 by 2 on the floor, its middle at (x -4, z -7). It does not block. When the player touches it, the gate opens for the rest of the game: it is gone and blocks nothing.
- Shots: pressing Space shoots a small ball from the player at speed 12, in the direction in which the player last moved (at the start: right). The player has 3 shots for the whole game, and the screen always says `Shots 3`. A ball disappears when it hits a wall, the closed gate or the guard.
- A guard that is hit is stunned for 3 seconds: it stands still, is blue, and does nothing to a player who touches it. Then it goes on as before.

Test that it works, and look at a picture of it at least once. You are done when all of the above is true and everything from before still works. Then answer with one short sentence.
