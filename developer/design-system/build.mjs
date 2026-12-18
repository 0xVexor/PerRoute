import {build} from 'esbuild'
import {writeFileSync as write,readFileSync as read} from 'node:fs'
await build({entryPoints:['main.tsx'],bundle:true,minify:true,outfile:'dist/app.js',loader:{'.woff2':'dataurl','.woff':'dataurl'}})
const html='<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>PerRoute · Demo</title><link rel="stylesheet" href="app.css"><div id="root"></div><script src="app.js"></script>'
for(let name of ['index','popup'])write('dist/'+name+'.html',html)
write('dist/manifest.json',JSON.stringify({manifest_version:3,name:'PerRoute · Design preview',version:'1.0',action:{default_popup:'popup.html'},options_page:'index.html'}))
write('Preview.html',html.replace(/<link[^>]+>/,()=>'<style>'+read('dist/app.css')+'</style>').replace('<script src="app.js">',()=>'<script>'+read('dist/app.js')))
