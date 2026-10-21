# E2E — ejecución sin interrumpir

Los E2E de `e2e_s1.py` y `e2e_s2*.py` arrancan el binario con `--service`: no crean ventana. Por eso deben ejecutarse sobre el display existente y **sin `--xephyr`**:

```bash
export DISPLAY=${DISPLAY:-:1}
export LD_LIBRARY_PATH=$PWD/target/debug

python3 examples/smoke.py $PWD/target/debug/nautaz
python3 examples/e2e_s2.py $PWD/target/debug/nautaz
python3 examples/e2e_s2_cancel.py $PWD/target/debug/nautaz
```

- No pasar `--xephyr` en tests automáticos: Xephyr abre una ventana negra visible y puede robar foco/cursor.
- Xephyr queda reservado a inspección visual manual (`--xephyr :9`).
- Si se necesita un display privado sin ventana, instalar y usar Xvfb (`Xvfb :99 -screen 0 1400x900x24` y `DISPLAY=:99`). En este entorno Xvfb no está instalado.
- `e2e_s1.py` mide el puntero físico; en el display compartido puede fallar si el usuario mueve el ratón. El resto de comprobaciones no depende de eso.
- Los scripts limpian sus procesos, sockets, perfiles, PIDs y logs al terminar; no dejar `nautaz`/`Xephyr` vivos.
