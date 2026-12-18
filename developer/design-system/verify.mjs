import {build} from 'esbuild'
import {writeFileSync} from 'node:fs'
import {createRequire} from 'node:module'
import assert from 'node:assert/strict'
globalThis.localStorage={getItem:()=>null}
const result=await build({stdin:{contents:"import App from './App';import React from 'react';import {renderToString} from 'react-dom/server';module.exports=(start,compact=false)=>renderToString(React.createElement(App,{start,compact}))",resolveDir:process.cwd()},platform:'node',bundle:true,write:false,loader:{'.css':'empty'}})
let m={exports:{}}
new Function('module','require',result.outputFiles[0].text)(m,createRequire(import.meta.url))
for(const [i,t] of ['Favorite servers','Fastest server','Add rule','CloudLink','Auto-reconnect','Reconnecting','CURRENT SITE'].entries())assert(m.exports(i).includes(t),t)
assert(m.exports(0,true).includes('github.com'))
console.log('8 renders passed')
