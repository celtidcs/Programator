//! El recorrido de la fase 1: por cada semilla, todos los encargos, cada uno en su carpeta nueva.
//! Recibe el motor, el reloj y lo que anota cada pasada desde fuera, para probarlo con dobles.

use std::path::Path;
use std::time::Duration;

use super::motor_de_la_tanda::MotorDeLaTanda;
use super::Pasado;
use crate::arnes::sesion::{Ajustes, EstadoMotor};
use crate::banco::ejecucion::{
    carpeta_de_la_pasada, pasar_encargo, preparar_carpeta, Preparacion, Recogida, Reloj,
};
use crate::banco::ficha::Encargo;
use crate::banco::mensajes;
use crate::error::Resultado;

/// Qué se pasa en la fase 1, y dónde.
pub struct Recorrido<'a, 'b> {
    pub encargos: &'a [Encargo],
    pub semillas: &'b [i64],
    /// Aquí va la carpeta de cada encargo y semilla.
    pub carpeta_de_trabajo: &'b Path,
    /// Cuánto se espera como mucho, antes de cada encargo, a que el motor esté cargado y libre.
    pub espera_del_motor: Duration,
}

/// Fase 1: por cada semilla, todos los encargos, cada uno en su carpeta nueva.
///
/// `asegurar` da el motor para una semilla: quien llama fija con ella el muestreo. El tiempo de un
/// encargo empieza con el motor ya libre: ni lo que tarda en soltar el anterior ni volver a
/// lanzarlo si se cayó cuentan contra él.
pub fn pasar_encargos<'a>(
    recorrido: &Recorrido<'a, '_>,
    preparacion: &Preparacion,
    ajustes: &Ajustes,
    asegurar: &mut dyn FnMut(i64) -> Resultado<EstadoMotor>,
    reloj: &mut dyn Reloj,
    avisar: &mut dyn FnMut(String),
    anotar: &mut dyn FnMut(&Pasado) -> Resultado<()>,
) -> Resultado<Vec<Pasado<'a>>> {
    let total = recorrido.encargos.len() * recorrido.semillas.len();
    let mut pasados = Vec::with_capacity(total);
    let mut motor = MotorDeLaTanda::nuevo(recorrido.espera_del_motor);
    for &semilla in recorrido.semillas {
        for encargo in recorrido.encargos {
            let paso = Paso {
                encargo,
                semilla,
                orden: (pasados.len() + 1, total),
                carpeta_de_trabajo: recorrido.carpeta_de_trabajo,
                preparacion,
                ajustes,
            };
            let pasado = paso.pasar_repitiendo_si_se_cae(
                &mut motor,
                &mut || asegurar(semilla),
                reloj,
                avisar,
            )?;
            avisar(paso.linea_de_avance(&pasado.recogida));
            anotar(&pasado)?;
            motor.tras_el_encargo(&pasado.recogida)?;
            pasados.push(pasado);
        }
    }
    Ok(pasados)
}

/// Un encargo con una semilla y lo que hace falta para pasarlo.
struct Paso<'a, 'p> {
    encargo: &'a Encargo,
    semilla: i64,
    /// Cuál es, y de cuántos.
    orden: (usize, usize),
    carpeta_de_trabajo: &'p Path,
    preparacion: &'p Preparacion<'p>,
    ajustes: &'p Ajustes<'p>,
}

impl<'a> Paso<'a, '_> {
    /// Pasa el encargo y, si el motor se cae, lo repite una vez desde cero: en otra carpeta, con
    /// todo su tiempo y sin sumar lo que gastó el primer intento.
    fn pasar_repitiendo_si_se_cae(
        &self,
        motor: &mut MotorDeLaTanda,
        asegurar: &mut dyn FnMut() -> Resultado<EstadoMotor>,
        reloj: &mut dyn Reloj,
        avisar: &mut dyn FnMut(String),
    ) -> Resultado<Pasado<'a>> {
        let mut caidas = Vec::new();
        let mut pasado = self.intentar(caidas.len(), motor, asegurar, reloj, avisar)?;
        if let Some(motivo) = pasado.recogida.caidas.first() {
            avisar(self.linea_de_repeticion(motivo));
            caidas.push(motivo.clone());
            pasado = self.intentar(caidas.len(), motor, asegurar, reloj, avisar)?;
        }
        caidas.append(&mut pasado.recogida.caidas);
        pasado.recogida.caidas = caidas;
        Ok(pasado)
    }

    /// Un intento, en la carpeta que le toca según las `caidas` anteriores.
    fn intentar(
        &self,
        caidas: usize,
        motor: &mut MotorDeLaTanda,
        asegurar: &mut dyn FnMut() -> Resultado<EstadoMotor>,
        reloj: &mut dyn Reloj,
        avisar: &mut dyn FnMut(String),
    ) -> Resultado<Pasado<'a>> {
        let carpeta = carpeta_de_la_pasada(
            self.carpeta_de_trabajo,
            &self.encargo.ficha.id,
            self.semilla,
            caidas,
        );
        preparar_carpeta(&carpeta, self.encargo, self.preparacion)?;
        let mut listo = Some(motor.listo(asegurar, reloj, avisar)?);
        let mut el_que_esta_listo = || match listo.take() {
            Some(motor) => Ok(EstadoMotor::Disponible(motor)),
            None => asegurar(),
        };
        let recogida = pasar_encargo(
            &carpeta,
            self.encargo,
            self.preparacion,
            self.ajustes,
            &mut el_que_esta_listo,
            reloj,
        )?;
        motor.tras_un_intento(&recogida);
        Ok(Pasado {
            encargo: self.encargo,
            semilla: self.semilla,
            carpeta,
            recogida,
        })
    }

    fn linea_de_repeticion(&self, motivo: &str) -> String {
        let (numero, total) = self.orden;
        let id = &self.encargo.ficha.id;
        mensajes::mensaje_de_encargo_que_se_repite(numero, total, id, self.semilla, motivo)
    }

    /// La línea que cuenta cómo quedó el encargo.
    fn linea_de_avance(&self, recogida: &Recogida) -> String {
        let (numero, total) = self.orden;
        let id = &self.encargo.ficha.id;
        let semilla = self.semilla;
        if let Some(motivo) = recogida.tumba_el_motor() {
            return mensajes::mensaje_de_encargo_que_tumba_el_motor(
                numero, total, id, semilla, motivo,
            );
        }
        mensajes::mensaje_de_avance(
            numero,
            total,
            id,
            semilla,
            mensajes::Plazo::segun(recogida.a_tiempo),
            recogida.duracion,
            recogida.entregas.len(),
        )
    }
}

#[cfg(test)]
mod pruebas {
    use std::collections::VecDeque;

    use super::super::dobles_de_prueba::{
        carpeta_tanda, criterio, datos, encargo, oficio, pasar, pedir, preparacion,
        ESPERA_DEL_MOTOR,
    };
    use super::*;
    use crate::arnes::ciclo::Limites;
    use crate::banco::pasadas;
    use crate::config::Verificacion;
    use crate::error::Error;
    use crate::motor::proceso::EstadoServidor;
    use crate::motor::{Mensaje, Motor, MotorDoble, Respuesta};
    use crate::reloj::RelojDeMentira;

    /// Lo que da `asegurar` cada vez que se le pide el motor.
    enum Turno {
        /// Contesta a todo lo que se le pida.
        Bien,
        /// Se cae al pedirle la primera respuesta.
        SeCae,
        /// Sigue con lo anterior.
        Ocupado,
        Cargando,
        /// El proceso terminó: lo dice una vez y la siguiente ya lanza otro.
        Terminado,
        SinConfigurar,
    }

    struct MotorOcupado;

    impl Motor for MotorOcupado {
        fn responder(&mut self, _: &[Mensaje]) -> Resultado<Respuesta> {
            unreachable!("no se le puede pedir nada mientras esté ocupado")
        }
        fn ocupado(&mut self) -> bool {
            true
        }
        fn contar_tokens(
            &mut self,
            _: &[Mensaje],
            _: &crate::motor::Vigilancia,
        ) -> Resultado<Option<u32>> {
            Ok(None)
        }
    }

    fn estado(turno: Turno) -> Resultado<EstadoMotor> {
        let doble = |motor| Ok(EstadoMotor::Disponible(Box::new(motor)));
        match turno {
            Turno::Bien => doble(MotorDoble::con_guion(vec![Respuesta::Texto(
                "Hecho.".into(),
            )])),
            Turno::SeCae => {
                doble(MotorDoble::con_guion(vec![]).con_salud_fija(EstadoServidor::NoDisponible))
            }
            Turno::Ocupado => Ok(EstadoMotor::Disponible(Box::new(MotorOcupado))),
            Turno::Cargando => Ok(EstadoMotor::Esperando),
            Turno::Terminado => Err(Error::MotorSinRespuesta("el motor se cerró".into())),
            Turno::SinConfigurar => Err(Error::ConfiguracionDelMotor("sin binario".into())),
        }
    }

    /// Lo que salió de pasar varios encargos con unos turnos del motor.
    struct Salida {
        /// De cada encargo, lo que duró y las veces que el motor se cayó con él.
        pasados: Resultado<Vec<(Duration, usize)>>,
        /// Las caídas de cada encargo que se guardó, también si la tanda paró.
        guardadas: Vec<usize>,
        /// Lo que quedó en la carpeta de trabajo de la tanda.
        carpetas: Vec<String>,
        avisos: Vec<String>,
        esperas: usize,
        turnos_sin_usar: usize,
    }

    /// Pasa `cuantos` encargos; cuando se acaban los `turnos`, se repite `despues`.
    fn pasar_con(cuantos: usize, turnos: Vec<Turno>, despues: fn() -> Turno) -> Salida {
        let carpeta = tempfile::tempdir().unwrap();
        let encargos: Vec<Encargo> = (1..=cuantos)
            .map(|n| {
                let ficha = format!("id = \"E0{n}\"\ntitulo = \"t\"\nfamilia = \"criterio\"\n");
                encargo(carpeta.path(), &ficha, None)
            })
            .collect();
        let mut turnos = VecDeque::from(turnos);
        let limites = Limites::default();
        let verificacion = Verificacion::default();
        let mut reloj = RelojDeMentira::default();
        let mut avisos = Vec::new();
        let mut guardadas = Vec::new();
        let trabajo = carpeta_tanda(carpeta.path());
        let pasados = pasar_encargos(
            &Recorrido {
                encargos: &encargos,
                semillas: &[42],
                carpeta_de_trabajo: &trabajo,
                espera_del_motor: ESPERA_DEL_MOTOR,
            },
            &preparacion(),
            &Ajustes::con_limites(&limites, &verificacion, &crate::terminal::TerminalReal),
            &mut |_| estado(turnos.pop_front().unwrap_or_else(despues)),
            &mut reloj,
            &mut |linea| avisos.push(linea),
            &mut |pasado| {
                guardadas.push(pasado.recogida.caidas.len());
                Ok(())
            },
        );
        let mut carpetas: Vec<String> = crate::ficheros::entradas(&trabajo)
            .unwrap()
            .iter()
            .map(|ruta| ruta.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        carpetas.sort();
        Salida {
            guardadas,
            carpetas,
            pasados: pasados.map(|pasados| {
                pasados
                    .iter()
                    .map(|p| (p.recogida.duracion, p.recogida.caidas.len()))
                    .collect()
            }),
            avisos,
            esperas: reloj.esperas(),
            turnos_sin_usar: turnos.len(),
        }
    }

    /// Lo que el motor tarda en soltar el encargo anterior, o en cargar, no cuenta contra el
    /// siguiente.
    #[test]
    fn el_reloj_de_un_encargo_empieza_con_el_motor_libre() {
        let salida = pasar_con(
            2,
            vec![
                Turno::Bien,
                Turno::Ocupado,
                Turno::Ocupado,
                Turno::Cargando,
                Turno::Bien,
            ],
            || unreachable!("no hacen falta más"),
        );

        assert_eq!(
            salida.pasados.unwrap(),
            vec![(Duration::ZERO, 0), (Duration::ZERO, 0)]
        );
        assert_eq!(salida.esperas, 3);
    }

    #[test]
    fn si_el_motor_no_queda_libre_la_tanda_para_y_lo_dice() {
        let salida = pasar_con(1, vec![], || Turno::Ocupado);

        let fallo = salida.pasados.unwrap_err().to_string();
        assert!(fallo.contains("600 s sin quedar libre"), "{fallo}");
        assert!(
            fallo.contains("tiempo_lectura_segundos» por encima de 600 s"),
            "{fallo}"
        );
    }

    /// Los turnos de un encargo que tumba el motor dos veces: la caída, el aviso de que terminó, y
    /// otra vez lo mismo al repetirlo.
    fn dos_caidas() -> Vec<Turno> {
        vec![
            Turno::SeCae,
            Turno::Terminado,
            Turno::SeCae,
            Turno::Terminado,
        ]
    }

    /// El que se cae a mitad se repite con el motor relanzado y en otra carpeta; si sale, vale.
    #[test]
    fn tras_una_caida_el_encargo_se_repite_desde_cero() {
        let salida = pasar_con(
            2,
            vec![
                Turno::SeCae,
                Turno::Terminado,
                Turno::Cargando,
                Turno::Bien,
                Turno::Bien,
            ],
            || unreachable!("no hacen falta más"),
        );

        assert_eq!(
            salida.pasados.unwrap(),
            [(Duration::ZERO, 1), (Duration::ZERO, 0)]
        );
        assert_eq!(
            salida.carpetas,
            [
                "E01-semilla-42",
                "E01-semilla-42-repetido",
                "E02-semilla-42"
            ]
        );
        let [se_repite, relanzado, hecho, otro] = salida.avisos.as_slice() else {
            panic!("{:?}", salida.avisos);
        };
        assert!(se_repite.contains("Se repite una vez"), "{se_repite}");
        assert!(relanzado.contains("Se vuelve a lanzar"), "{relanzado}");
        assert!(hecho.contains("[1/2] E01, semilla 42: 0 s"), "{hecho}");
        assert!(otro.contains("[2/2] E02"), "{otro}");
    }

    /// Dos caídas con el mismo encargo no se repiten más, y la tanda sigue con el siguiente.
    #[test]
    fn el_encargo_que_tumba_el_motor_dos_veces_no_se_repite_otra() {
        let mut turnos = dos_caidas();
        turnos.push(Turno::Bien);
        let salida = pasar_con(2, turnos, || unreachable!("no hacen falta más"));

        assert_eq!(salida.guardadas, [2, 0]);
        let cuenta = salida.avisos.iter().find(|a| a.contains("semilla 42: 0, "));
        assert!(
            cuenta.is_some_and(|a| a.contains("dos veces")),
            "{:?}",
            salida.avisos
        );
    }

    /// Para también si el tercero es el último, y los tres quedan guardados.
    #[test]
    fn con_tres_encargos_seguidos_que_tumban_el_motor_la_tanda_para() {
        for cuantos in [3, 5] {
            let turnos = (0..3).flat_map(|_| dos_caidas()).collect();
            let salida = pasar_con(cuantos, turnos, || {
                unreachable!("ya tendría que haber parado")
            });

            let fallo = salida.pasados.unwrap_err().to_string();
            assert!(fallo.contains("3 encargos seguidos"), "{fallo}");
            assert!(fallo.contains("--banco-comprobar"), "{fallo}");
            assert_eq!(salida.guardadas, [2, 2, 2]);
        }
    }

    /// Solo un encargo que acaba sin caída pone la cuenta a cero, también si acabó al repetirlo.
    #[test]
    fn un_encargo_que_acaba_vuelve_a_empezar_la_cuenta() {
        let mut turnos = Vec::new();
        for _ in 0..2 {
            turnos.extend(dos_caidas());
            turnos.extend(dos_caidas());
            turnos.extend([Turno::SeCae, Turno::Terminado, Turno::Bien]);
        }
        let salida = pasar_con(6, turnos, || unreachable!("no hacen falta más"));

        assert!(salida.pasados.is_ok());
        assert_eq!(salida.guardadas, [2, 2, 1, 2, 2, 1]);
    }

    /// Que el motor no arranque no gasta la repetición: el modelo no llegó a ver el encargo. Tras
    /// una caída, el aviso de que el motor terminó no cuenta como un arranque fallido.
    #[test]
    fn un_arranque_fallido_no_gasta_la_repeticion() {
        let salida = pasar_con(
            1,
            vec![
                Turno::Terminado,
                Turno::Terminado,
                Turno::SeCae,
                Turno::Terminado,
                Turno::Terminado,
                Turno::Terminado,
                Turno::Bien,
            ],
            || unreachable!("no hacen falta más"),
        );

        assert_eq!(salida.pasados.unwrap(), [(Duration::ZERO, 1)]);
    }

    #[test]
    fn a_la_tercera_vez_seguida_que_no_arranca_la_tanda_para() {
        let salida = pasar_con(1, vec![], || Turno::Terminado);

        let fallo = salida.pasados.unwrap_err().to_string();
        assert!(fallo.contains("no ha arrancado 3 veces"), "{fallo}");
        assert!(fallo.contains("el motor se cerró"), "{fallo}");
        assert_eq!(salida.avisos.len(), 2);
    }

    #[test]
    fn un_motor_mal_configurado_para_la_tanda_a_la_primera() {
        let salida = pasar_con(1, vec![Turno::SinConfigurar, Turno::Bien], || {
            unreachable!("no hacen falta más")
        });

        assert!(matches!(
            salida.pasados,
            Err(Error::ConfiguracionDelMotor(_))
        ));
        assert_eq!(salida.turnos_sin_usar, 1);
    }

    /// `--banco-comprobar` vuelve a leer la pasada otro día: tiene que saber cuántas caídas
    /// hubo y en qué carpeta quedó lo que vale.
    #[test]
    fn lo_que_paso_con_el_motor_se_guarda_y_se_recupera() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![criterio(carpeta.path())];
        let mut pasados = pasar(carpeta.path(), &encargos, vec![vec![]]);
        let trabajo = carpeta_tanda(carpeta.path()).join(crate::banco::tanda::CARPETA_DE_TRABAJO);
        std::fs::create_dir(trabajo.join("E01-semilla-42-repetido")).unwrap();
        for (caidas, donde) in [
            (0, "E01-semilla-42"),
            (1, "E01-semilla-42-repetido"),
            (2, "E01-semilla-42-repetido"),
        ] {
            pasados[0].recogida.caidas = vec!["el motor se cerró".into(); caidas];
            let guardadas = pasadas::PasadasDeTanda {
                tanda: datos(),
                pasadas: pasados.iter().map(pasadas::PasadaGuardada::de).collect(),
            };

            let texto = pasadas::componer_toml(&guardadas).unwrap();
            let leidas = pasadas::leer_toml(&texto).unwrap();
            let recuperados =
                pasadas::recuperar(&leidas.pasadas, &encargos, &trabajo, preparacion().agente)
                    .unwrap();

            let recogida = &recuperados[0].recogida;
            assert_eq!(recogida.caidas, pasados[0].recogida.caidas);
            assert_eq!(recuperados[0].carpeta, trabajo.join(donde));
        }
    }

    #[test]
    fn cada_pasada_queda_en_disco_en_cuanto_termina() {
        let carpeta = tempfile::tempdir().unwrap();
        let encargos = vec![criterio(carpeta.path()), oficio(carpeta.path())];
        pasar(
            carpeta.path(),
            &encargos,
            vec![
                vec![Respuesta::Texto("El protocolo dice esto.".into())],
                vec![
                    pedir(
                        "escribir_propuesta",
                        serde_json::json!({"nombre": "rangos.rs", "contenido": "pub fn r() {}\n"}),
                    ),
                    pedir("publicar", serde_json::json!({"texto": "Entregado."})),
                ],
            ],
        );

        let guardadas = pasadas::cargar(&carpeta_tanda(carpeta.path())).unwrap();

        assert_eq!(guardadas.tanda, datos());
        assert_eq!(guardadas.pasadas.len(), 2);
        assert_eq!(guardadas.pasadas[1].encargo, "E03");
        assert_eq!(guardadas.pasadas[1].entregas, vec!["rangos.rs".to_string()]);
        assert!(guardadas.pasadas.iter().all(|p| p.a_tiempo));
        let texto = pasadas::componer_toml(&guardadas).unwrap();
        assert_eq!(pasadas::leer_toml(&texto).unwrap(), guardadas);
    }
}
