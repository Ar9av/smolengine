fn walker_tick(g, me) {
  me.turn += held("left") - held("right");
  ahead(me, held("ahead") * 30 - held("back") * 30);
  g.high = height(me.x, me.z);
  g.trees = count("pine");
  g.shore = height(0, 2900);
}
