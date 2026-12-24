/*!
 * @name lxmusic-api-rust
 * @description cinderhk
 * @version 0.1.0
 * @author cinderhk
 */
const { EVENT_NAMES, request, on, send } = globalThis.lx;

// 在后台“系统设置”中生成签名密钥。请勿分享填入密钥后的脚本。
const CONFIG = {
  "baseUrl": "http://127.0.0.1:10000",
  "signingKey": "",
  "sources": {"kw":{"name":"酷我音乐","type":"music","actions":["musicUrl"],"qualitys":["128k","320k","flac","flac24bit"]},"kg":{"name":"酷狗音乐","type":"music","actions":["musicUrl"],"qualitys":["128k","320k","flac","flac24bit"]},"tx":{"name":"QQ音乐","type":"music","actions":["musicUrl"],"qualitys":["128k","320k","flac","flac24bit"]},"wy":{"name":"网易云音乐","type":"music","actions":["musicUrl"],"qualitys":["128k","320k","flac","flac24bit"]},"mg":{"name":"咪咕音乐","type":"music","actions":["musicUrl"],"qualitys":["128k","320k","flac","flac24bit"]},"qishui":{"name":"汽水音乐","type":"music","actions":["musicUrl"],"qualitys":["128k"]}},
  "timeoutMs": 14000
};

// BEGIN LX1
/* @noble/hashes
The MIT License (MIT)

Copyright (c) 2022 Paul Miller (https://paulmillr.com)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the “Software”), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED “AS IS”, WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
*/
"use strict";var LX1=(()=>{var S=Object.defineProperty;var j=Object.getOwnPropertyDescriptor;var X=Object.getOwnPropertyNames;var M=Object.prototype.hasOwnProperty;var K=(e,t)=>{for(var s in t)S(e,s,{get:t[s],enumerable:!0})},N=(e,t,s,n)=>{if(t&&typeof t=="object"||typeof t=="function")for(let r of X(t))!M.call(e,r)&&r!==s&&S(e,r,{get:()=>t[r],enumerable:!(n=j(t,r))||n.enumerable});return e};var R=e=>N(S({},"__esModule",{value:!0}),e);var v={};K(v,{randomHex:()=>Z,sign:()=>$});function J(e){return e instanceof Uint8Array||ArrayBuffer.isView(e)&&e.constructor.name==="Uint8Array"}function G(e){if(!Number.isSafeInteger(e)||e<0)throw new Error("positive integer expected, got "+e)}function l(e,...t){if(!J(e))throw new Error("Uint8Array expected");if(t.length>0&&!t.includes(e.length))throw new Error("Uint8Array expected of length "+t+", got length="+e.length)}function k(e){if(typeof e!="function"||typeof e.create!="function")throw new Error("Hash should be wrapped by utils.createHasher");G(e.outputLen),G(e.blockLen)}function H(e,t=!0){if(e.destroyed)throw new Error("Hash instance has been destroyed");if(t&&e.finished)throw new Error("Hash#digest() has already been called")}function T(e,t){l(e);let s=t.outputLen;if(e.length<s)throw new Error("digestInto() expects output buffer of length at least "+s)}function p(...e){for(let t=0;t<e.length;t++)e[t].fill(0)}function m(e){return new DataView(e.buffer,e.byteOffset,e.byteLength)}function x(e,t){return e<<32-t|e>>>t}var P=typeof Uint8Array.from([]).toHex=="function"&&typeof Uint8Array.fromHex=="function",q=Array.from({length:256},(e,t)=>t.toString(16).padStart(2,"0"));function L(e){if(l(e),P)return e.toHex();let t="";for(let s=0;s<e.length;s++)t+=q[e[s]];return t}function z(e){if(typeof e!="string")throw new Error("string expected");return new Uint8Array(new TextEncoder().encode(e))}function A(e){return typeof e=="string"&&(e=z(e)),l(e),e}var y=class{};function V(e){let t=n=>e().update(A(n)).digest(),s=e();return t.outputLen=s.outputLen,t.blockLen=s.blockLen,t.create=()=>e(),t}var B=class extends y{constructor(t,s){super(),this.finished=!1,this.destroyed=!1,k(t);let n=A(s);if(this.iHash=t.create(),typeof this.iHash.update!="function")throw new Error("Expected instance of class which extends utils.Hash");this.blockLen=this.iHash.blockLen,this.outputLen=this.iHash.outputLen;let r=this.blockLen,i=new Uint8Array(r);i.set(n.length>r?t.create().update(n).digest():n);for(let o=0;o<i.length;o++)i[o]^=54;this.iHash.update(i),this.oHash=t.create();for(let o=0;o<i.length;o++)i[o]^=106;this.oHash.update(i),p(i)}update(t){return H(this),this.iHash.update(t),this}digestInto(t){H(this),l(t,this.outputLen),this.finished=!0,this.iHash.digestInto(t),this.oHash.update(t),this.oHash.digestInto(t),this.destroy()}digest(){let t=new Uint8Array(this.oHash.outputLen);return this.digestInto(t),t}_cloneInto(t){t||(t=Object.create(Object.getPrototypeOf(this),{}));let{oHash:s,iHash:n,finished:r,destroyed:i,blockLen:o,outputLen:c}=this;return t=t,t.finished=r,t.destroyed=i,t.blockLen=o,t.outputLen=c,t.oHash=s._cloneInto(t.oHash),t.iHash=n._cloneInto(t.iHash),t}clone(){return this._cloneInto()}destroy(){this.destroyed=!0,this.oHash.destroy(),this.iHash.destroy()}},_=(e,t,s)=>new B(e,t).update(s).digest();_.create=(e,t)=>new B(e,t);function Q(e,t,s,n){if(typeof e.setBigUint64=="function")return e.setBigUint64(t,s,n);let r=BigInt(32),i=BigInt(4294967295),o=Number(s>>r&i),c=Number(s&i),f=n?4:0,a=n?0:4;e.setUint32(t+f,o,n),e.setUint32(t+a,c,n)}function O(e,t,s){return e&t^~e&s}function W(e,t,s){return e&t^e&s^t&s}var E=class extends y{constructor(t,s,n,r){super(),this.finished=!1,this.length=0,this.pos=0,this.destroyed=!1,this.blockLen=t,this.outputLen=s,this.padOffset=n,this.isLE=r,this.buffer=new Uint8Array(t),this.view=m(this.buffer)}update(t){H(this),t=A(t),l(t);let{view:s,buffer:n,blockLen:r}=this,i=t.length;for(let o=0;o<i;){let c=Math.min(r-this.pos,i-o);if(c===r){let f=m(t);for(;r<=i-o;o+=r)this.process(f,o);continue}n.set(t.subarray(o,o+c),this.pos),this.pos+=c,o+=c,this.pos===r&&(this.process(s,0),this.pos=0)}return this.length+=t.length,this.roundClean(),this}digestInto(t){H(this),T(t,this),this.finished=!0;let{buffer:s,view:n,blockLen:r,isLE:i}=this,{pos:o}=this;s[o++]=128,p(this.buffer.subarray(o)),this.padOffset>r-o&&(this.process(n,0),o=0);for(let h=o;h<r;h++)s[h]=0;Q(n,r-8,BigInt(this.length*8),i),this.process(n,0);let c=m(t),f=this.outputLen;if(f%4)throw new Error("_sha2: outputLen should be aligned to 32bit");let a=f/4,u=this.get();if(a>u.length)throw new Error("_sha2: outputLen bigger than state");for(let h=0;h<a;h++)c.setUint32(4*h,u[h],i)}digest(){let{buffer:t,outputLen:s}=this;this.digestInto(t);let n=t.slice(0,s);return this.destroy(),n}_cloneInto(t){t||(t=new this.constructor),t.set(...this.get());let{blockLen:s,buffer:n,length:r,finished:i,destroyed:o,pos:c}=this;return t.destroyed=o,t.finished=i,t.length=r,t.pos=c,r%s&&t.buffer.set(n),t}clone(){return this._cloneInto()}},d=Uint32Array.from([1779033703,3144134277,1013904242,2773480762,1359893119,2600822924,528734635,1541459225]);var Y=Uint32Array.from([1116352408,1899447441,3049323471,3921009573,961987163,1508970993,2453635748,2870763221,3624381080,310598401,607225278,1426881987,1925078388,2162078206,2614888103,3248222580,3835390401,4022224774,264347078,604807628,770255983,1249150122,1555081692,1996064986,2554220882,2821834349,2952996808,3210313671,3336571891,3584528711,113926993,338241895,666307205,773529912,1294757372,1396182291,1695183700,1986661051,2177026350,2456956037,2730485921,2820302411,3259730800,3345764771,3516065817,3600352804,4094571909,275423344,430227734,506948616,659060556,883997877,958139571,1322822218,1537002063,1747873779,1955562222,2024104815,2227730452,2361852424,2428436474,2756734187,3204031479,3329325298]),b=new Uint32Array(64),I=class extends E{constructor(t=32){super(64,t,8,!1),this.A=d[0]|0,this.B=d[1]|0,this.C=d[2]|0,this.D=d[3]|0,this.E=d[4]|0,this.F=d[5]|0,this.G=d[6]|0,this.H=d[7]|0}get(){let{A:t,B:s,C:n,D:r,E:i,F:o,G:c,H:f}=this;return[t,s,n,r,i,o,c,f]}set(t,s,n,r,i,o,c,f){this.A=t|0,this.B=s|0,this.C=n|0,this.D=r|0,this.E=i|0,this.F=o|0,this.G=c|0,this.H=f|0}process(t,s){for(let h=0;h<16;h++,s+=4)b[h]=t.getUint32(s,!1);for(let h=16;h<64;h++){let w=b[h-15],g=b[h-2],F=x(w,7)^x(w,18)^w>>>3,U=x(g,17)^x(g,19)^g>>>10;b[h]=U+b[h-7]+F+b[h-16]|0}let{A:n,B:r,C:i,D:o,E:c,F:f,G:a,H:u}=this;for(let h=0;h<64;h++){let w=x(c,6)^x(c,11)^x(c,25),g=u+w+O(c,f,a)+Y[h]+b[h]|0,U=(x(n,2)^x(n,13)^x(n,22))+W(n,r,i)|0;u=a,a=f,f=c,c=o+g|0,o=i,i=r,r=n,n=g+U|0}n=n+this.A|0,r=r+this.B|0,i=i+this.C|0,o=o+this.D|0,c=c+this.E|0,f=f+this.F|0,a=a+this.G|0,u=u+this.H|0,this.set(n,r,i,o,c,f,a,u)}roundClean(){p(b)}destroy(){this.set(0,0,0,0,0,0,0,0),p(this.buffer)}};var C=V(()=>new I);function D(e){return typeof TextEncoder!="undefined"?new Uint8Array(new TextEncoder().encode(e)):Uint8Array.from(e,t=>t.charCodeAt(0))}function Z(e){return L(crypto.getRandomValues(new Uint8Array(e)))}function $(e,t,s,n,r=""){let i=String(Math.floor(Date.now()/1e3)),o=L(C(D(r))),c=["LX1",t,s,i,n,o].join(`
`);return{"X-LX-Timestamp":i,"X-LX-Nonce":n,"X-LX-Signature":L(_(C,D(e),D(c)))}}return R(v);})();
/*! Bundled license information:

@noble/hashes/esm/utils.js:
  (*! noble-hashes - MIT License (c) 2022 Paul Miller (paulmillr.com) *)
*/
// END LX1

function signedHeaders(path) {
  if (!/^[a-f0-9]{64}$/.test(CONFIG.signingKey)) throw new Error('请配置 64 位签名密钥');
  const utils = globalThis.lx.utils;
  const nonce = utils?.crypto?.randomBytes && utils.buffer?.bufToString
    ? utils.buffer.bufToString(utils.crypto.randomBytes(16), 'hex')
    : globalThis.crypto?.getRandomValues ? LX1.randomHex(16) : '';
  if (!/^[a-fA-F0-9]{32}$/.test(nonce)) throw new Error('当前客户端不支持安全随机数');
  return LX1.sign(CONFIG.signingKey, 'GET', path, nonce);
}

function songId(source, music, quality) {
  const meta = music.meta || {};
  if (source === 'kg') return music._types?.[quality]?.hash || meta._qualitys?.[quality]?.hash || music.hash || meta.hash;
  if (source === 'mg') return music.copyrightId || meta.copyrightId || meta.songId || music.songmid;
  if (source === 'qishui') return music.qishuiTrackId || meta.qishuiTrackId || meta.songId || music.songmid;
  return meta.songId ?? music.songmid ?? music.id;
}

function sourceError(status, message, requestId) {
  // lxserver 用此 HTTP 404 提示判定当前源不可用，跳过同一源的重试。
  const error = new Error((status === 404 ? '返回的链接不可用 (HTTP 404): ' : '') + message
    + (requestId ? ' [request_id=' + requestId + ']' : ''));
  error.statusCode = status;
  error.retryable = status !== 404;
  error.request_id = requestId;
  return error;
}

async function fetchMusicUrl(source, musicInfo, quality) {
  const id = songId(source, musicInfo, quality);
  if (id === undefined || id === null || id === '') throw new Error('歌曲缺少平台 ID');
  const path = '/url?source=' + encodeURIComponent(source)
    + '&songId=' + encodeURIComponent(String(id)) + '&quality=' + encodeURIComponent(quality);
  return new Promise((resolve, reject) => {
    const url = CONFIG.baseUrl.replace(/\/+$/, '') + path;
    request(url, { method: 'GET', timeout: CONFIG.timeoutMs, headers: signedHeaders(path) }, (error, response) => {
      const status = response?.statusCode;
      const requestId = response?.headers?.['x-request-id'];
      if (error) return reject(sourceError(status, '音源请求失败: ' + error.message, requestId));
      let body = response?.body;
      if (typeof body === 'string') {
        try { body = JSON.parse(body); } catch (_) { return reject(sourceError(status, '音源返回非 JSON 数据', requestId)); }
      }
      if (response?.statusCode !== 200) {
        return reject(sourceError(status, body?.message || '音源 HTTP 状态: ' + status, body?.request_id || requestId));
      }
      if (!body || Number(body.code) !== 200 || typeof body.url !== 'string' || !/^https?:\/\//i.test(body.url)) {
        return reject(sourceError(Number(body?.code) === 404 ? 404 : status,
          body?.message || '音源未返回有效的播放链接', body?.request_id || requestId));
      }
      resolve(body.url);
    });
  });
}

on(EVENT_NAMES.request, async ({ action, source, info }) => {
  if (!CONFIG.sources[source]) throw new Error('不支持的音乐源: ' + source);
  if (action !== 'musicUrl') throw new Error('不支持的操作: ' + action);
  if (!info?.musicInfo || !info.type) throw new Error('参数不完整');
  return fetchMusicUrl(source, info.musicInfo, info.type);
});

send(EVENT_NAMES.inited, { openDevMode: false, status: true, sources: CONFIG.sources });
