// Plays with a gamepad that is not there, through the code of the web page that reads one. node tests/pad.mjs
import { deepStrictEqual as same } from 'node:assert';
import { readFileSync } from 'node:fs';

const code = readFileSync(new URL('../web/player.js', import.meta.url), 'utf8').match(/\/\/ ---- A gamepad\n[^]*?(?=\n\/\/ ---- )/)[0];
let pad, state = 0, said = [];
const say = (name) => (...all) => { said.push([name, ...all].join(' ')); };
const engine = { state: () => state, pause: say('pause'), again: say('again'), steer: (...n) => say('steer')(...n.map(Math.round)) };
const { hold, gamepad } = new Function('engine', 'key', 'document', 'navigator', `${code}; return { hold, gamepad };`)(
  engine, (name, down) => say(down ? '+' : '-')(name), { hasFocus: () => true }, { getGamepads: () => [null, pad] });
/** What happens when these buttons are down and the sticks are there. */
const now = (buttons = [], axes = [0, 0, 0, 0]) => {
  pad = { connected: true, axes, buttons: Array.from({ length: 16 }, (_, i) => ({ pressed: buttons.includes(i) })) };
  said = [];
  gamepad(0.1);
  return said.join(', ');
};

// The game says what B and the left trigger do, and the others get what is left, up to eleven.
const many = 'abcdefghi'.split('').map((c) => [c, [c.toUpperCase()]]);
hold({}, [...many, ['roll', ['R', 'PadB']], ['zoom', ['PadL2']]], []);
now();
same(now([1]), '+ R');
same(now([6]), '- R, + PadL2');
same(now([0, 2, 3, 7, 5, 4, 10, 11, 8]), `- PadL2, ${[...'ABCFEDGHI'].map((c) => `+ ${c}`).sort().join(', ')}`);
now();

// The ways are controls too, and up is the same as A here.
hold({ up: 'Space', left: 'A' }, [['left', ['A']], ['up', ['Space', 'Up', 'W']], ['use', ['E']]], []);
now();
same(now([0]), '+ Space');
same(now([0], [0, -1]), '', 'one key, however it is pressed');
same(now([2]), '- Space, + E');
same(now(), '- E');

hold({ left: 'A', right: 'D' }, [['buy', ['B']], ['fire', ['Mouse']], ['hop', ['W', 'Space']], ['use', ['E']]], ['buy']);
same(now(), '');
same(now([0], [0.9, 0]), '+ D, + W');
same(now([0], [0.9, 0]), '', 'a key that stays down is said once');
same(now([15, 7, 2]), '- W, + E, + Mouse');
same(now([3], [0, 1]), '- D, - E, - Mouse, + B');
same(now([9]), 'pause, - B');
same(now([9], [0, 0, 1, 0]), '', 'only some games turn');
state = 16;
same(now([], [0.1, 0.1, 1, -0.5]), 'steer 20 5');
// A menu opens while A is down.
same(now([0]), '+ W');
state = 64;
same(now([0]), '- W');
same(now([0, 13]), '+ Down');
same(now(), '- Down');
same(now([0]), '+ Enter');
state = 0;
same(now([0]), '- Enter', 'who presses the last button does not hop');
same(now(), '');
same(now([0]), '+ W');
state = 4;
same(now([0]), '- W');
now();
same(now([0]), 'again');
state = 0;
now();
now([0]);
pad = undefined;
said = [];
gamepad(0.1);
same(said, ['- W'], 'a gamepad that is gone lets go');
console.log('ok: a gamepad plays, turns, pauses, chooses and starts again');
