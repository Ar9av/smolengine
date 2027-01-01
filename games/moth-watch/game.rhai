// The keeper throws sparks at moths, where the mouse points.

fn keeper_start(g, me) {
  // `night` is kept when the game is closed. Later nights have more moths.
  g.need = 8 + 2 * g.night;
}

fn keeper_tick(g, me) {
  me.vx = (held("right") - held("left")) * me.speed;
  me.vz = (held("down") - held("up")) * me.speed;
  aim(me);

  g.charge = toward(g.charge, 6.0, 0.03);
  g.wait = toward(g.wait, 0.0, 1.0);
  if held("fire") == 1 && g.wait == 0.0 {
    g.wait = 14.0;
    if g.charge >= 1.0 {
      g.charge -= 1.0;
      shoot(create("spark", me.x, me.y + 0.4, me.z), 20);
      sound("throw");
    } else if pressed("fire") { sound("empty"); }
  }

  // Moths come from all sides, and faster each night.
  let pause = 2.4 - 0.15 * g.night;
  if every(if pause < 0.8 { 0.8 } else { pause }) && g.caught + count("moth") < g.need {
    let way = random() * 6.28;
    create("moth", sin(way) * 13, 3 + 2 * random(), cos(way) * 8);
  }
}

fn spark_tick(g, me) {
  me.left -= 1;
  if me.left <= 0 { remove(me); }
}

fn spark_touch(g, me, other) {
  if other.kind == "moth" {
    g.caught += 1;
    sound("catch");
    burst(other);
    remove(other);
    remove(me);
    if g.caught >= g.need {
      g.night += 1;
      sound("dawn");
      win("Night " + g.night + " brings more moths");
    }
  } else if other.kind != "keeper" && other.kind != "sheet" && other.kind != "spark" {
    remove(me);
  }
}

fn moth_tick(g, me) {
  me.age += 1;
  // The closest sheet that still hangs.
  let prey = ();
  for s in all("sheet") {
    if !s.down && (prey == () || distance(me, s) < distance(me, prey)) { prey = s; }
  }
  if prey == () { return; }
  let far = distance(me, prey);
  let flutter = sin(me.age * 0.23);
  if far > 0.7 {
    let speed = me.speed + 0.15 * g.night;
    me.vx = (prey.x - me.x) / far * speed + cos(me.age * 0.07);
    me.vy = (prey.y - me.y) / far * speed + flutter;
    me.vz = (prey.z - me.z) / far * speed + sin(me.age * 0.05);
    me.turn = atan(me.vx, me.vz).to_degrees();
    return;
  }
  me.vx = (prey.x - me.x) * 2;
  me.vy = flutter;
  me.vz = (prey.z - me.z) * 2;
  let before = prey.hp;
  prey.hp -= 0.12;
  if before > 66 && prey.hp <= 66 { prey.color = "#c9b48a"; }
  if before > 33 && prey.hp <= 33 { prey.color = "#94744c"; }
  if prey.hp <= 0 {
    prey.down = true;
    cut(prey);
    sound("drop");
    g.hang -= 1;
    if g.hang == 0 { sound("lost"); lose("The moths ate all the laundry"); }
  }
}
