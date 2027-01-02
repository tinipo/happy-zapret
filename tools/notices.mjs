// Run from the source directory. Use Node 20+ and the local locked Windows Cargo cache.
// node tools/notices.mjs [path-to-cargo-metadata.json]
import {execFileSync} from "node:child_process";
import {readFileSync, readdirSync, writeFileSync} from "node:fs";
import {dirname, join} from "node:path";
import {TextDecoder} from "node:util";
const target = 'x86_64-pc-windows-msvc';
const read = path => new TextDecoder('utf-8', {fatal:true}).decode(readFileSync(path)).replace(/\r\n/g, '\n');
const run = (tool,...args) => execFileSync(tool,args,{encoding:'utf8',maxBuffer:32*1024*1024}).trim();
const cargo = (cmd,...args) => run('cargo',cmd,'--locked','--offline',...args);
const meta = JSON.parse(process.argv[2] ? read(process.argv[2]) :
    cargo('metadata','--format-version','1','--filter-platform',target));
const key = pkg => pkg.name+' v'+pkg.version;
const all = new Map(meta.packages.map(pkg=>[key(pkg),pkg]));
const root = meta.packages.find(pkg=>pkg.id===meta.resolve.root);
function tree(edges) {
    const keys = new Set(cargo('tree','--target',target,'-e',edges,'--prefix','none','--format','{p}')
        .split(/\r?\n/).map(line=>line.split(' ').slice(0,2).join(' ')));
    if (!keys.delete(key(root))) throw Error('Wrong Cargo root');
    for (const id of keys) if (!all.has(id)) throw Error('Missing metadata for '+id);
    return [...keys].sort();
}
const normal = tree('normal');
const build = tree('normal,build').filter(id=>!normal.includes(id));
const docs = new Map();
function add(text) {
    text = text.replace(/[ \t]+$/gm, '').trimEnd();
    if (!text) throw Error('Empty notice');
    if (!docs.has(text)) docs.set(text,'['+String(docs.size+1).padStart(3,'0')+']');
    return docs.get(text);
}
function crate(id) {
    const pkg=all.get(id), dir=dirname(pkg.manifest_path);
    if (!pkg.license) throw Error('No license expression for '+id);
    const files = readdirSync(dir,{recursive:true,withFileTypes:true})
        .filter(f=>f.isFile() && /^(?:licen[cs]e|notice|copyright|copying|unlicense)(?:[.\-_]|$)/i.test(f.name))
        .map(f=>join(f.parentPath,f.name).slice(dir.length+1).replaceAll('\\','/')).sort();
    const out=[id+'  |  '+pkg.license];
    if (pkg.authors.length) out.push('  Authors: '+pkg.authors.join(', '));
    out.push('  https://crates.io/crates/'+pkg.name+'/'+pkg.version);
    if (pkg.repository) out.push('  '+pkg.repository);
    const texts = files.map(file=>read(join(dir,file)));
    if (!texts.some(text=>text.length>500)) throw Error('Missing license text for '+id);
    files.forEach((file,i)=>out.push('  '+file+' '+add(texts[i])));
    return out.join('\n');
}
const sections = ['happy zapret '+root.version+'  |  Windows x64  |  Third-party notices',
    'Лицензии сторонних компонентов\n\nВерсии определены по Cargo.lock для '+target+
    '. Одинаковые тексты приведены один раз. Номера в квадратных скобках отсылают к полным текстам ниже. Указаны варианты лицензирования из манифестов пакетов. Инструменты сборки приведены отдельно. Тестовые зависимости исключены.',
    '1. Зависимости приложения ('+normal.length+')', ...normal.map(crate),
    '2. Зависимости только для сборки ('+build.length+')', ...build.map(crate),
    '3. Шрифты и графика',
    'JetBrains Mono Regular, SemiBold  |  SIL OFL 1.1  '+add(read('assets/JetBrainsMono-OFL.txt'))+
    '\n  https://github.com/JetBrains/JetBrainsMono',
    'Saitamaar, 16 px (метрики и штрихи символов)  |  SIL OFL 1.1  '+add(read('assets/OFL.txt')),
    'Pursuer, текстовая реконструкция\n  https://giphy.com/gifs/art-ascii-detudoumpouku-HwE6lukm7fgqY\n  Отдельный текст лицензии исходной анимации в проекте отсутствует.',
    '4. Стандартная библиотека Rust',
    run('rustc','--version')+'\n  https://thanks.rust-lang.org\n  Copyrights in the Rust Standard Library are retained by their contributors.'];
const rust = join(run('rustc','--print','sysroot'),'share','doc','rust','licenses');
for (const name of ['MIT','Apache-2.0']) sections.push('  '+name+' '+add(read(join(rust,name+'.txt'))));
sections.push('5. Тексты лицензий и уведомлений');
for (const [text,index] of docs) sections.push('='.repeat(72)+'\n'+index+'\n\n'+text);
writeFileSync('docs/THIRD-PARTY-NOTICES.txt',sections.join('\n\n')+'\n','utf8');
console.log(normal.length+' normal, '+build.length+' build-only, '+docs.size+' distinct texts');
