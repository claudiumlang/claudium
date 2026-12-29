#[derive(Clone, Copy)]
struct Body { x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, mass: f64 }

fn step(bodies: &mut Vec<Body>, dt: f64) {
    let n = bodies.len();
    for i in 0..n {
        let mut a = bodies[i];
        for j in i + 1..n {
            let b = bodies[j];
            let dx = a.x - b.x;
            let dy = a.y - b.y;
            let dz = a.z - b.z;
            let d2 = dx * dx + dy * dy + dz * dz;
            let mag = dt / (d2 * d2.sqrt());
            a.vx -= dx * b.mass * mag;
            a.vy -= dy * b.mass * mag;
            a.vz -= dz * b.mass * mag;
            bodies[j].vx += dx * a.mass * mag;
            bodies[j].vy += dy * a.mass * mag;
            bodies[j].vz += dz * a.mass * mag;
        }
        bodies[i] = a;
    }
    for b in bodies {
        b.x += dt * b.vx;
        b.y += dt * b.vy;
        b.z += dt * b.vz;
    }
}
fn energy(bodies: &Vec<Body>) -> f64 {
    let mut e = 0.0;
    for (i, b) in bodies.iter().enumerate() {
        e += 0.5 * b.mass * (b.vx * b.vx + b.vy * b.vy + b.vz * b.vz);
        for j in i + 1..bodies.len() {
            let c = bodies[j];
            let dx = b.x - c.x;
            let dy = b.y - c.y;
            let dz = b.z - c.z;
            e -= b.mass * c.mass / (dx * dx + dy * dy + dz * dz).sqrt();
        }
    }
    e
}
fn main() {
    let mut bodies: Vec<Body> = Vec::new();
    for i in 0..5 {
        let far = i as f64 * 5.0;
        let speed = if i == 0 { 0.0 } else { (100.0 / far).sqrt() };
        bodies.push(Body {
            x: far, y: 0.0, z: 0.1 * far,
            vx: 0.0, vy: speed, vz: 0.0,
            mass: if i == 0 { 100.0 } else { 0.1 },
        });
    }
    println!("{:?}", energy(&bodies));
    for _ in 0..3000000 { step(&mut bodies, 0.001); }
    println!("{:?}", energy(&bodies));
}
