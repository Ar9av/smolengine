// A village is a file of its own. It comes when the walker is near and goes when it is far, and remembers what happened in it.
fn walker_tick(g, me) {
  ahead(me, (held("ahead") - held("back")) * 12);
  me.turn += (held("left") - held("right")) * 3;
  g.houses = count("house");
}
fn coin_touch(g, me, other) {
  if other.kind == "walker" { g.coins += 1; remove(me); }
}
// Runs once for each keeper, also when the village comes back.
fn keeper_start(g, me) { g.met += 1; }
