# Cierre de fases

1. Antes de programar una fase o subfase, escribe sus criterios de
   aceptación numerados (F2.1-C1, C2...) y cómo se comprueba cada uno.
   Espera mi aprobación. Después no se cambian sin mi permiso.
2. Mantén [CRITERIOS.md](CRITERIOS.md) con cada criterio en: PENDIENTE, IMPLEMENTADO
   o VERIFICADO.
3. VERIFICADO exige evidencia: prueba ejecutada con su salida, o pasos
   que yo pueda repetir. Leer el código no basta.
4. Un mock, stub, TODO o función sin conectar cuenta como PENDIENTE.
5. No puedes declarar una fase cerrada ni abrir la siguiente si queda
   un criterio sin VERIFICAR, incluidas las fases anteriores.
6. No muevas, borres ni aplaces criterios por tu cuenta. Si uno está
   bloqueado, dímelo y la fase queda ABIERTA.
