# DTX — versión automática fusionada

Compresor DTX en Rust con interfaz gráfica y CLI. Conserva Auto, los perfiles manuales y el contenedor multiarchivo DTXA; incluye Helium, perfiles lossless Lithium, Berilium y Nitrogen, perfiles con pérdida Boron, Carbón y Oxygen, y conversión de formatos raster.

## Compresión de archivos

```bash
cargo run --release -- compress -i entrada.bin -o salida.dtx --auto
cargo run --release -- compress -i entrada.bin -o protium.dtx --protium
cargo run --release -- compress -i entrada.bin -o tritium.dtx --tritium
cargo run --release -- compress -i entrada.bin -o deuterium.dtx --deuterium
cargo run --release -- decompress -i salida.dtx -o restaurado.bin
```

- **Auto** prueba los candidatos existentes y comprime con el ganador.
- **Protium** usa zstd nivel 22 y prioriza el tamaño.
- **Tritium** usa zstd nivel 1 y prioriza la velocidad.
- **Deuterium** usa BWT+MTF+RLE+Range1.

## Berilium: compresión lossless de vídeo

Berilium acepta contenedores de vídeo reconocidos: MP4/MOV/3GP, MKV/WebM, AVI, FLV, MPEG-TS/PS y Ogg Theora. Comprime los bytes originales sin recodificar el flujo de vídeo, por lo que la descompresión recupera exactamente el archivo de entrada y comprueba su tamaño y CRC. El nivel **5–16** es esfuerzo de búsqueda: prueba todos los niveles Zstandard desde 5 hasta el elegido y conserva el payload más pequeño. Los vídeos ya comprimidos pueden reducirse poco.

```bash
cargo run --release -- compress -i video.mp4 -o video.dtx --berilium --berilium-level 10
cargo run --release -- decompress -i video.dtx -o video-restaurado.mp4
```

## Carbón: compresión con pérdida de vídeo

Carbón recodifica el vídeo como H.264 dentro de Matroska (MKV), usando FFmpeg. El nivel **8–26** es el CRF de H.264: 8 conserva más calidad y 26 aplica mucha más pérdida. Las pistas de audio se copian sin recodificarlas. Al descomprimir se obtiene un vídeo `.mkv` recodificado, no los bytes del archivo original. Se necesita FFmpeg instalado y disponible como `ffmpeg`.

```bash
cargo run --release -- compress -i video.mp4 -o video-carbon.dtx --carbon --carbon-level 26
cargo run --release -- decompress -i video-carbon.dtx -o video-carbon.mkv
```

## Lithium: compresión lossless de imágenes

Lithium acepta imágenes PNG, JPEG, WebP, BMP, GIF y TIFF. Comprime el archivo original como bytes, sin recodificar los píxeles: al descomprimir se recupera exactamente el archivo de entrada. El nivel **3–13** indica esfuerzo de búsqueda: se prueban todos los niveles Zstandard desde 3 hasta el elegido y se conserva el resultado más pequeño. Así, subir el nivel puede tardar más, pero nunca empeora el tamaño respecto a un nivel Lithium inferior. Las imágenes ya comprimidas pueden ofrecer poca reducción.

```bash
cargo run --release -- compress -i foto.png -o foto.dtx --lithium --lithium-level 9
cargo run --release -- decompress -i foto.dtx -o foto-restaurada.png
```

## Boron: compresión con pérdida de imágenes

Boron recodifica imágenes raster como JPEG. El nivel **6–21** se traduce a calidad JPEG de 95 a 20: 6 conserva más detalle y 21 aplica mucha más pérdida. Las transparencias se componen sobre blanco y las imágenes animadas usan el primer fotograma. Al descomprimir se obtiene un `.jpg` recodificado; para conservar cada byte usa Lithium.

```bash
cargo run --release -- compress -i foto.png -o foto-boron.dtx --boron --boron-level 21
cargo run --release -- decompress -i foto-boron.dtx -o foto-boron.jpg
```

## Nitrogen y Oxygen: compresión de audio

Nitrogen comprime lossless los bytes originales de archivos WAV, AIFF, FLAC, MP3, AAC, Ogg/Opus y M4A. La restauración es byte a byte; el nivel **3–13** busca el payload Zstandard más pequeño y los formatos de audio ya comprimidos pueden reducirse poco.

```bash
cargo run --release -- compress -i voz.wav -o voz.dtx --nitrogen --nitrogen-level 9
cargo run --release -- decompress -i voz.dtx -o voz-restaurada.wav
```

Oxygen recodifica el primer flujo de audio como Opus dentro de Ogg, por lo que el resultado es con pérdida y al descomprimir se obtiene audio Opus, no los bytes originales. El bitrate configurable es **32–256 kbit/s** y requiere FFmpeg con libopus.

```bash
cargo run --release -- compress -i voz.wav -o voz-oxygen.dtx --oxygen --oxygen-bitrate 128
cargo run --release -- decompress -i voz-oxygen.dtx -o voz.opus
```

Los demás gases nobles quedan reservados para futuras herramientas misceláneas; esta versión no añade esas herramientas.

## Conversión de imágenes

La operación `convert` y la pestaña **Conversión** permiten convertir a PNG, JPEG, WebP, BMP o TIFF. WebP se genera sin pérdida. JPEG es con pérdida y permite elegir calidad entre 1 y 100; las zonas transparentes se componen sobre blanco. Si la entrada es un GIF animado, la conversión usa el primer fotograma.

En la pestaña **Conversión** también puedes seleccionar varias imágenes y guardarlas en una carpeta de destino. El redimensionado opcional ajusta cada imagen dentro del ancho y alto máximos indicados, conserva la proporción y no amplía imágenes pequeñas. Los resultados por lotes se guardan con el sufijo `_convertida`; si el nombre ya existe, se añade un número para no sobrescribirlo.

```bash
cargo run --release -- convert -i foto.png -o foto.webp --format webp
cargo run --release -- convert -i foto.png -o foto.jpg --format jpeg --quality 90
```

## Cifrado Helium

Helium es una operación independiente: **cifra, no comprime**. Usa XChaCha20-Poly1305 autenticado y una llave aleatoria de 256 bits. Genera una llave una sola vez y guárdala en un lugar seguro; quien tenga el archivo de llave puede descifrar los archivos.

```bash
cargo run --release -- helium keygen -o helium.key
cargo run --release -- helium encrypt -i entrada.bin -o salida.helium --key helium.key --level 3
cargo run --release -- helium decrypt -i salida.helium -o restaurado.bin --key helium.key
```

Los niveles válidos son **3 a 10**. El nivel aumenta el coste de derivación Argon2id (nivel × 8 MiB de memoria y nivel pasadas). La GUI permite crear llaves, cifrar y descifrar.

## Empaquetado multiarchivo DTXA

```bash
cargo run --release -- pack -i carpeta -o paquete.dtxa --algorithm tritium
cargo run --release -- pack -i uno.txt -i datos.bin -o paquete.dtxa --algorithm protium
cargo run --release -- unpack -i paquete.dtxa -o extraido/
```

`pack` acepta uno o más archivos y directorios. Las rutas internas de directorios son relativas; al extraer, DTX valida rutas y CRC para rechazar rutas inseguras o datos dañados. Los perfiles DTXA son `tritium`, `protium` y `deuterium`.

## Interfaz gráfica

Ejecuta `cargo run --release` sin argumentos. La GUI incluye pestañas para **Comprimir** (Lithium/Berilium/Nitrogen lossless y Boron/Carbón/Oxygen con pérdida), **Descomprimir**, **Helium**, **Varios archivos**, **Conversión**, entrenamiento, pruebas y benchmarks. El benchmark añade Berilium para vídeo y Nitrogen para audio cuando reconoce esos formatos.

## Compatibilidad

La lectura de `.dtx` mantiene FAST-S v8, reconoce los formatos Protium/Tritium de versiones previas y conserva Lithium (versión 12), Berilium (versión 13), Boron (versión 14) y Carbón (versión 15). Nitrogen y Oxygen usan las versiones 16 y 17. Auto mantiene sus candidatos y regla de selección originales.
