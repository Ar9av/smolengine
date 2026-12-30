Build a small 3D game called Crystal Run in the current folder.

Axes: x goes right, y goes up, z comes toward the viewer. All sizes and positions are in the same unit. A camera above and in front of the player looks down at it at an angle and follows it.

- Room: a floor from x -12 to 12 and z -8 to 8, top at y 0, with walls 1 high just outside all four edges. Nothing leaves the room.
- Inner wall: a box 1 wide (x -0.5 to 0.5), from z -8 to z 2, 2 high. It blocks the player, the guard and the guard's view. The gap from z 2 to z 8 is open.
- Player: a capsule, radius 0.4, height 1.6. It starts at x -10, z 6. A and D (left, right) and W and S (up = away from the viewer, down) move it at speed 5 as long as they are held, and it stops at once when they are let go. Diagonal movement is not faster. It slides along walls.
- Base: a flat pad on the floor, x -12 to -8 and z 4 to 8. It does not block.
- Crystals: three, about 0.8 in size, at (x -10, z -5), (x -4, z 7.4) and (x 1.4, z -7). They glow and turn slowly. A player who carries nothing picks one up by touching it. It is then shown above the player's head. Only one can be carried at a time, and the player's speed is 3.5 while carrying. Touching the base with a crystal delivers it.
- Guard: a red ball, radius 0.6. It rolls or slides along x 11 between z -6 and z 6 at speed 3, back and forth. At the start it is at z 0 and moves toward z 6. When the player is within 4 units and no wall is between them, it chases the player at speed 4.5. When it has not seen the player for 2 seconds, it goes back to its patrol.
- When the guard touches the player, the player loses a life and is put back at the start. A carried crystal goes back to its original place.
- The player has 3 lives. The game is won when all three crystals are delivered, and lost when no lives are left or after 90 seconds.
- On the screen, always, exactly in this form: `Crystals 0 / 3`, `Lives 3` and `Time 90` (seconds left, rounded up). At the end also `You win` or `You lose`, and then everything stops.
- It has shadows, and colors that make everything easy to tell apart.

Test that it works, and look at a picture of it at least once. You are done when all of the above is true. Then answer with one short sentence.
