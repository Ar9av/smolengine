fn car_tick(g, me) {
  drive(me, held("gas") - held("back"), held("left") - held("right"));
  g.gone = me.z;
}

// Straight on, so that it crosses from one square of ground to the next.
fn walker_tick(g, me) { ahead(me, 6); }
