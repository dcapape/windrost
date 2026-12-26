// Lo que prueba boa: un poco de todo lo que se usa en un guion corriente.
class Receta {
  #partes = new Map();
  añadir(nombre, gramos) {
    this.#partes.set(nombre, gramos);
    return this;
  }
  total() {
    return [...this.#partes.values()].reduce((suma, gramos) => suma + gramos, 0);
  }
  *porcentajes() {
    for (const [nombre, gramos] of this.#partes) {
      yield `${nombre} ${((gramos * 100) / this.total()).toFixed(1)} %`;
    }
  }
}

const pan = new Receta().añadir("harina", 500).añadir("agua", 350).añadir("sal", 10);
console.log("total:", pan.total());
console.log([...pan.porcentajes()].join(", "));
console.log(JSON.stringify({ fecha: "2026-12-26".replace(/(\d+)-(\d+)-(\d+)/, "$3/$2/$1") }));
console.log(2n ** 100n, Math.hypot(3, 4), "ñandú".toUpperCase());
try {
  null.nada;
} catch (error) {
  console.log("error:", error instanceof TypeError);
}
const doble = async (n) => n * 2;
doble(21).then((n) => console.log("promesa:", n));
