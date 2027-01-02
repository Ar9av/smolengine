fn walker_tick(g, me) {
  ahead(me, (held("ahead") - held("back")) * 8);
  me.turn += (held("left") - held("right")) * 2;
  g.passed = 6 - me.z;
}
