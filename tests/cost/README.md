# What it costs an agent

Fresh agents build a small 3D game (`build.md`), and other fresh agents change a finished one (`change.md`), with Smolengine and with three.js. Hidden key presses (`checks.json`) decide whether a game works: `grade.py` reads only the text on the screen. An agent whose game fails gets the failed checks once and may repair it; that counts too.

The rules were fixed before the first scored run:

- The measure is all tokens: sent, read from the cache and written. The list price is shown beside it.
- To pass, a change may use at most 1.0 times the tokens of three.js, and a first build at most 1.5 times (means of two runs).
- A game that still fails after its repair is a failed run.
- Changes start from the first build of that engine that passes every check, the same one for both runs.

`three.js` agents get a browser player with an exact clock, keys and pictures (`browser.mjs`), which most agents would not have.

Two runs differ too much to judge a small change, so for the second round, also fixed before it started: four new runs of each task with the changed Smolengine, two more of each with three.js, and the means of four decide. Changes start from the same games as in the first round.
