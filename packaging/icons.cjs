// Export the original Perekin mark. Only needed when changing the SVG.
// npm install --no-save @resvg/resvg-js@2.6.2
// node packaging/icons.cjs
const fs = require('node:fs');
const {Resvg} = require('@resvg/resvg-js');
const svg = fs.readFileSync('assets/perekin.svg', 'utf8');
const render = (source, width) => new Resvg(source, {fitTo:{mode:'width',value:width}}).render();
const mac = svg.replace('viewBox="0 0 40 40"', 'viewBox="-5 -5 50 50"');
fs.writeFileSync('assets/mac.png', render(mac,1024).asPng());
fs.writeFileSync('assets/window.png',render(svg,256).asPng());

// DIBs for small shell icons and a PNG at 256px for Explorer's large view.
function dib(image, size) {
    const stride = 4 * Math.ceil(size / 32);
    const buf = Buffer.alloc(40 + size * size * 4 + stride * size);
    const rgba = image.pixels;
    buf.writeUInt32LE(40,0);
    buf.writeUInt32LE(size,4);
    buf.writeUInt32LE(size*2,8);
    buf.writeUInt16LE(1,12);
    buf.writeUInt16LE(32,14);
    buf.writeUInt32LE(size*size*4,20);
    for(let y=0;y<size;y++) for(let x=0;x<size;x++){
        const src = 4*((size-1-y)*size+x), dst=40+4*(y*size+x);
        buf[dst]=rgba[src+2];buf[dst+1]=rgba[src+1];
        buf[dst+2]=rgba[src];buf[dst+3]=rgba[src+3];
        if(!rgba[src+3]) buf[40+4*size*size+y*stride+(x>>3)] |= 128>>(x%8);
    }
    return buf;
}
const sizes=[16,20,24,32,40,48,64,96,128,256];
const header=Buffer.alloc(6+16*sizes.length);
header.writeUInt16LE(1,2);
header.writeUInt16LE(sizes.length,4);
let offset=header.length;
const images=sizes.map((size,i)=>{
    const image=render(svg,size);
    const bytes=size===256 ? image.asPng() : dib(image,size);
    const entry=6+i*16;
    header[entry]=header[entry+1]=size%256;
    header.writeUInt16LE(1,entry+4);
    header.writeUInt16LE(32,entry+6);
    header.writeUInt32LE(bytes.length,entry+8);
    header.writeUInt32LE(offset,entry+12);
    offset+=bytes.length;
    return bytes;
});
fs.writeFileSync('assets/perekin.ico',Buffer.concat([header,...images]));

// Illustrations and monochrome toolbar symbols for the desktop UI.
for (const [name, width] of [['transfer', 900], ['symbols', 1536]]) {
    const source = fs.readFileSync(`assets/${name}.svg`, 'utf8');
    fs.writeFileSync(`assets/${name}.png`, render(source, width).asPng());
}
