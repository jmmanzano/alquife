# Instalación manual de Alquife en Windows

Lo más sencillo es usar el instalador, `alquife-windows-x86_64-setup.exe`, que está en la [página de descargas](https://github.com/jmmanzano/alquife/releases). Esta guía es para el zip, `alquife-windows-x86_64.zip`, que se instala con `install.bat`.

## Instalación

1. Descarga `alquife-windows-x86_64.zip` y extrae todo su contenido en una carpeta
2. Ejecuta `install.bat` haciendo doble clic
3. El script:
   - Copia `alquife.exe` a `%LOCALAPPDATA%\Alquife\`
   - Crea accesos directos en el menú Inicio y en el escritorio
   - Descarga e instala FFmpeg si no está disponible
   - Añade la carpeta a la variable PATH del usuario

Los accesos directos abren Alquife en la terminal. Para abrir la ventana, escribe `alquife gui` en una terminal nueva.

### Ubicación de los archivos

| Tipo | Ubicación |
|------|-----------|
| **Ejecutable** | `%LOCALAPPDATA%\Alquife\alquife.exe` |
| **Configuración** | `%LOCALAPPDATA%\Alquife\config.toml` |
| **Temas** | `%LOCALAPPDATA%\Alquife\themes\` |
| **Skins de la ventana** | `%LOCALAPPDATA%\Alquife\skins\` |
| **Ecualizadores** | `%LOCALAPPDATA%\Alquife\equalizer\` |
| **Canciones guardadas** | `%LOCALAPPDATA%\Alquife\cache\songs\` |
| **Cola de reproducción** | `%LOCALAPPDATA%\Alquife\queue.json` |
| **Estado de la interfaz** | `%LOCALAPPDATA%\Alquife\ui_state.json` |
| **Registro** | `%LOCALAPPDATA%\Alquife\alquife.log` |
| **FFmpeg** (si lo descarga el script) | `%LOCALAPPDATA%\Alquife\ffmpeg\bin\` |

### Instalación en otra carpeta

```batch
install.bat "C:\ruta\personalizada\Alquife"
```

La configuración se guarda igualmente en `%LOCALAPPDATA%\Alquife\`.

## Pasar al instalador

El instalador nuevo se puede ejecutar sin desinstalar antes: retira el programa que dejó `install.bat` en `%LOCALAPPDATA%\Alquife\` y conserva la configuración.

## Desinstalación

**Atención:** `uninstall.bat` borra la carpeta `%LOCALAPPDATA%\Alquife\` completa, con la configuración, los temas, las skins y los ecualizadores. Si quieres conservarlos, copia antes esa carpeta a otro sitio.

1. Ejecuta `uninstall.bat`
2. Confirma la desinstalación

También elimina los accesos directos y quita la carpeta de la variable PATH del usuario. Si instalaste Alquife en otra carpeta, esa carpeta hay que borrarla a mano.
