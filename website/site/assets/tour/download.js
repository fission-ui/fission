// The tutorial already has all the sources for Copy and View. Build the
// uncompressed archive locally from those same UTF-8 bytes, including offline.
function sourceZip(files, folder = 'estimate') {
  const utf = new TextEncoder(),
    chunks = [],
    entries = [];
  let offset = 0;
  const u16 = (n) => new Uint8Array([n, n >>> 8]);
  const u32 = (n) => new Uint8Array([n, n >>> 8, n >>> 16, n >>> 24]);
  const crc32 = (bytes) => {
    let crc = -1;
    for (const byte of bytes) {
      crc ^= byte;
      for (let i = 0; i < 8; i++) crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
    }
    return ~crc;
  };
  for (const [name, content] of Object.entries(files)) {
    const file = utf.encode(folder + '/' + name),
      data = utf.encode(content);
    const fields = [
      u16(20),
      u16(0x800),
      u16(0),
      u16(0),
      u16(0x5d8d),
      u32(crc32(data)),
      u32(data.length),
      u32(data.length),
      u16(file.length),
      u16(0),
    ];
    chunks.push(u32(0x04034b50), ...fields, file, data);
    entries.push(u32(0x02014b50), u16(20), ...fields, u16(0), u16(0), u16(0), u32(0), u32(offset), file);
    offset += 30 + file.length + data.length;
  }
  const directory = new Blob(entries),
    n = Object.keys(files).length;
  return new Blob(
    [
      ...chunks,
      directory,
      u32(0x06054b50),
      u16(0),
      u16(0),
      u16(n),
      u16(n),
      u32(directory.size),
      u32(offset),
      u16(0),
    ],
    { type: 'application/zip' },
  );
}
export function downloadZip(files, folder = 'estimate') {
  const url = URL.createObjectURL(sourceZip(files, folder));
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = folder + '.zip';
  document.body.append(anchor);
  anchor.click();
  anchor.remove();
  setTimeout(() => URL.revokeObjectURL(url), 30000);
}

export const targetFiles = (id, models) => {
  const [key, feature, entry] = {
    terminal: ['terminal', 'terminal-shell', ''],
    ssr: [
      'server',
      'server',
      '[server]\nentry = "crate::app::server"\ndefault_route_mode = "server_private"\n\n[package.docker]\nport = 8080\n',
    ],
    'static-site': [
      'site',
      'site',
      '[site]\nentry = "crate::app::site"\ntitle = "Website and app prices"\nroutes = []\n',
    ],
  }[id];
  let name = 'estimate-' + id;
  return {
    'Cargo.toml':
      '[package]\nname = "' +
      name +
      '"\nversion = "0.1.0"\nedition = "2021"\npublish = false\n\n[dependencies]\nanyhow = "1"\nserde = { version = "1", features = ["derive"] }\nfission = { version = "0.16.0", default-features = false, features = ["' +
      feature +
      '"] }\n',
    'fission.toml':
      'targets = ["' +
      id +
      '"]\n\n[app]\nname = "' +
      name +
      '"\napp_id = "com.example.' +
      name.replaceAll('-', '') +
      '"\nversion = "0.1.0"\nbuild = 1\n\n' +
      entry,
    'src/main.rs':
      'fn main() -> anyhow::Result<()> {\n    ' + name.replaceAll('-', '_') + '::app::run()\n}\n',
    'src/lib.rs': 'pub mod app;\npub mod labels;\n',
    'src/app.rs': models.model + models[key],
    'src/labels.rs': models.labels,
  };
};
