# What it costs an agent

Fresh agents build a small 3D game (`build.md`), and other fresh agents change a finished one (`change.md`), with Smolengine and with three.js. Hidden key presses (`checks.json`) test the main rules of the game: `grade.py` reads only the text on the screen. An agent whose game fails gets the failed checks once and may repair it; that counts too.

The rules were fixed before the first scored run:

- The measure is all tokens: sent, read from the cache and written. The list price is shown beside it.
- To pass, a change may use at most 1.0 times the tokens of three.js, and a first build at most 1.5 times (means of two runs).
- A game that still fails after its repair is a failed run.
- Changes start from the first build of that engine that passes every check, the same one for both runs.

`three.js` agents get a browser player with an exact clock, keys and pictures (`browser.mjs`).

Two runs differ too much to judge a small change, so for the second round, also fixed before it started: four new runs of each task with the changed Smolengine, two more of each with three.js, and the means of four decide. Changes start from the same games as in the first round.

## Results, 2026-12-30

**The goal was missed in the first two rounds, and first builds met it in a third, after `find` was added (see below).** It needed both limits. Changing a game costs about as much as with three.js, but a first build takes more than twice the tokens, also after the one round of fixes that the plan allowed.

`claude-sonnet-5-6` at medium effort, three.js 0.184. The plan was 8 runs; the second round made it 20. Together with a try-out of $0.14 they cost $6.44 at list prices. No game needed its repair. After a review the checks became stricter (speed while carrying, diagonal speed, errors on the page), and all 20 games passed those too. No check covers whether the guard sees through the inner wall or when it gives up. One picture of each game was looked at.

Ratios compare with the mean of all four three.js runs. Against only the two of round 1, round 1 is 2.04x and 1.20x.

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

What this does and does not show:

- The runs of a change overlap between the engines, so 0.90x means "about the same", not "proven cheaper". It is also not proven that the fixes between the rounds helped.
- For first builds there is no overlap: every Smolengine run used more than every three.js run. The rise from 1.99x to 2.35x comes from one long run.
- Tokens and prices disagree about first builds: 1.44x by price would be within 1.5x. Most of the tokens are earlier parts of the conversation that are read again, which is cheap. Tokens were the rule.

Why first builds probably cost more:

- The games themselves are about half as long (6.0 KB against 10.6 KB), but the agents write about as much in total.
- Smolengine agents wrote 12 to 30 commands that play the game, three.js agents 2 to 7. Many of them hunt for keys that make something happen, such as the guard seeing the player. Every request sends the whole conversation again: 15 requests against 9.
- Every agent also read both extra guide pages, in round 2 although the guide said that the first page is enough for most games.
- The permission rules refused about two commands per run on both sides, but only for Smolengine were some of them plays. This explains a part at most: the two builds without any refusal used 303k and 350k tokens.

Between the rounds: steps in a play that follow each other, the route of the player in reports, and the camera in the guide.

## Round 3: first builds with `find`, 2026-12-30

`smolengine find` searches for the keys that make something true, so agents need not hunt for them. Fixed before the run: four new first builds, their mean against the same four three.js runs, the same limit of 1.5x (278k tokens).

| Mean per run | three.js (4 runs) | Smolengine, round 2 | Smolengine, round 3 (4 runs) |
|---|---|---|---|
| First build, tokens | 185k | 435k, 2.35x | 194k, **1.05x** |
| First build, list price | $0.214 | $0.307, 1.44x | $0.199, 0.93x |
| Requests | 9 | 15 | 8 |

The runs used 153k, 191k, 248k and 186k tokens and cost $0.80 together. All four games passed all 14 checks at the first try.

- Every run is below every earlier Smolengine run, and they overlap with three.js: "about the same", not "cheaper".
- All four agents used `find`, 3 to 7 times each, and nearly all searches worked at the first try.
- `find` was developed on games made from this same task. How much it helps with other games is not known.
- The three.js runs were not repeated, and the page of the guide about `find` changed together with the program.
- Changes were not measured again. Their 0.90x is from before `find`.
- The browser player for three.js lay in the folder with the checks in rounds 1 and 2. One three.js agent saw the path, none opened the checks. In round 3 it was a copy elsewhere.

What limits this test: one game, one model, few runs. The browser player given to three.js may make it cheaper than it is for agents without one.
