# What it costs an agent

Fresh agents build a small 3D game (`build.md`), and other fresh agents change a finished one (`change.md`), with Smolengine and with three.js. Hidden key presses (`checks.json`) decide whether a game works: `grade.py` reads only the text on the screen. An agent whose game fails gets the failed checks once and may repair it; that counts too.

The rules were fixed before the first scored run:

- The measure is all tokens: sent, read from the cache and written. The list price is shown beside it.
- To pass, a change may use at most 1.0 times the tokens of three.js, and a first build at most 1.5 times (means of two runs).
- A game that still fails after its repair is a failed run.
- Changes start from the first build of that engine that passes every check, the same one for both runs.

`three.js` agents get a browser player with an exact clock, keys and pictures (`browser.mjs`), which most agents would not have.

Two runs differ too much to judge a small change, so for the second round, also fixed before it started: four new runs of each task with the changed Smolengine, two more of each with three.js, and the means of four decide. Changes start from the same games as in the first round.

## Results, 2026-12-30

`claude-sonnet-5-6` at medium effort, three.js 0.184. All 20 games passed every hidden check on the first try, so no run needed its repair. Everything together cost $6.44 at list prices, with a try-out of $0.14.

| Mean per run | three.js (4 runs) | Smolengine, round 1 (2 runs) | Smolengine, round 2 (4 runs) | Allowed |
|---|---|---|---|---|
| First build, tokens | 185k | 368k, 1.99x | 435k, **2.35x** | 1.5x |
| First build, list price | $0.214 | $0.283, 1.33x | $0.307, 1.44x | |
| Change, tokens | 487k | 588k, 1.21x | 438k, **0.90x** | 1.0x |
| Change, list price | $0.383 | $0.368, 0.96x | $0.346, 0.90x | |

Every run, in thousands of tokens:

| | First build | Change |
|---|---|---|
| three.js | 165, 196, 202, 175 | 438, 540, 380, 591 |
| Smolengine, round 1 | 434, 303 | 570, 606 |
| Smolengine, round 2 | 636, 350, 356, 398 | 548, 364, 424, 418 |

**Changes pass, first builds do not.** The runs of a change overlap between the engines, so 0.90x means "about the same", not "proven cheaper". For first builds there is no overlap: every Smolengine run used more than every three.js run.

Why first builds cost more:

- The games themselves are about half as long (6.0 KB against 10.6 KB), and the agents write about as much in total.
- Smolengine agents played their game 12 to 30 times, three.js agents 3 to 7 times. Most of the extra plays hunt for keys that make something happen, such as the guard seeing the player. Every request sends the whole conversation again: 15 requests against 9.
- Every agent also read both extra guide pages, although the guide says that the first page is enough for most games.

Between the rounds: steps in a play that follow each other, the route of the player in reports, and the camera in the guide. This did not help first builds.

What limits this test: one game, one model, few runs. The browser player given to three.js makes three.js cheaper than it is for most agents. The permission rules refused about two harmless commands per run on both sides.
