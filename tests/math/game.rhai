// Every function with fractions that rules can call. Mac, Linux and web must agree on the last digit of the sum.
fn one_tick(g, me) {
    let x = random() * 6.0 - 3.0;
    let y = random() * 50.0 + 0.001;
    let u = random() * 2.0 - 1.0;
    let all = [
        sin(x), cos(x), tan(x), asin(u), acos(u), atan(x), sinh(x), cosh(x), tanh(x), asinh(x), acosh(y + 1.0), atanh(u * 0.99),
        exp(x), ln(y), log(y), sqrt(y), atan(x, y), hypot(x, y), pow(y, x), log(y, 3.0),
        floor(x), ceiling(x), round(x), int(x), fraction(x), abs(x), x % 0.7, x / y, to_degrees(x), to_radians(y), sign(x).to_float()
    ];
    for v in all { g.sum += v; }
    g.whole += to_int(y * 1000.0) % 7;
    me.x = g.sum;
    me.turn = x * 100.0;
}
