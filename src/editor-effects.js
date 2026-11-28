// Raster effects are composed before editable annotations are drawn.
window.SerashotEffects=(()=>{
 let cachedBase=null,cachedSortKey='',cachedSorted=null,cachedSurfaceKey='',cachedSurface=null;
 function makeCanvas(w,h){const c=document.createElement('canvas');c.width=w;c.height=h;return c;}
 function rounded(c,x,y,w,h,r){r=Math.max(0,Math.min(r,w/2,h/2));c.beginPath();c.moveTo(x+r,y);c.lineTo(x+w-r,y);c.quadraticCurveTo(x+w,y,x+w,y+r);c.lineTo(x+w,y+h-r);c.quadraticCurveTo(x+w,y+h,x+w-r,y+h);c.lineTo(x+r,y+h);c.quadraticCurveTo(x,y+h,x,y+h-r);c.lineTo(x,y+r);c.quadraticCurveTo(x,y,x+r,y);c.closePath();}
 function sortedBase(image,w,h,fx){
  if(image!==cachedBase){cachedBase=image;cachedSortKey='';cachedSorted=null;cachedSurfaceKey='';}
  if(!fx.sort)return image;
  const key=[w,h,fx.sortDirection,fx.sortThreshold,fx.sortLength].join(':');if(key===cachedSortKey&&cachedSorted)return cachedSorted;
  const c=makeCanvas(w,h),x=c.getContext('2d',{willReadFrequently:true});x.drawImage(image,0,0,w,h);const im=x.getImageData(0,0,w,h),d=im.data,vertical=fx.sortDirection==='vertical',lines=vertical?w:h,length=vertical?h:w,threshold=fx.sortThreshold*2.55,maxRun=fx.sortLength;
  const offset=(line,n)=>(vertical?(n*w+line):(line*w+n))*4;
  for(let line=0;line<lines;line++){let n=0;while(n<length){let i=offset(line,n),lum=(d[i]*299+d[i+1]*587+d[i+2]*114)/1000;if(d[i+3]===0||lum<threshold){n++;continue;}const start=n,run=[];while(n<length&&n-start<maxRun){i=offset(line,n);lum=(d[i]*299+d[i+1]*587+d[i+2]*114)/1000;if(d[i+3]===0||lum<threshold)break;run.push([lum,d[i],d[i+1],d[i+2],d[i+3]]);n++;}run.sort((a,b)=>a[0]-b[0]);for(let j=0;j<run.length;j++){i=offset(line,start+j);d[i]=run[j][1];d[i+1]=run[j][2];d[i+2]=run[j][3];d[i+3]=run[j][4];}}}
  x.putImageData(im,0,0);cachedSortKey=key;cachedSorted=c;return c;
 }
 function triangle(ctx,img,a,b,c,A,B,C){const det=a.x*(b.y-c.y)+b.x*(c.y-a.y)+c.x*(a.y-b.y);if(Math.abs(det)<1e-8)return;const ax=(A.x*(b.y-c.y)+B.x*(c.y-a.y)+C.x*(a.y-b.y))/det,bx=(A.x*(c.x-b.x)+B.x*(a.x-c.x)+C.x*(b.x-a.x))/det,cx=(A.x*(b.x*c.y-c.x*b.y)+B.x*(c.x*a.y-a.x*c.y)+C.x*(a.x*b.y-b.x*a.y))/det,ay=(A.y*(b.y-c.y)+B.y*(c.y-a.y)+C.y*(a.y-b.y))/det,by=(A.y*(c.x-b.x)+B.y*(a.x-c.x)+C.y*(b.x-a.x))/det,cy=(A.y*(b.x*c.y-c.x*b.y)+B.y*(c.x*a.y-a.x*c.y)+C.y*(a.x*b.y-b.x*a.y))/det;ctx.save();const mid={x:(A.x+B.x+C.x)/3,y:(A.y+B.y+C.y)/3},expand=p=>{const dx=p.x-mid.x,dy=p.y-mid.y,k=1+3/Math.max(1,Math.hypot(dx,dy));return{x:mid.x+dx*k,y:mid.y+dy*k};},AA=expand(A),BB=expand(B),CC=expand(C);ctx.beginPath();ctx.moveTo(AA.x,AA.y);ctx.lineTo(BB.x,BB.y);ctx.lineTo(CC.x,CC.y);ctx.closePath();ctx.clip();ctx.transform(ax,ay,bx,by,cx,cy);const sx=Math.max(0,Math.min(a.x,b.x,c.x)-5),sy=Math.max(0,Math.min(a.y,b.y,c.y)-5),sw=Math.min(img.width,Math.max(a.x,b.x,c.x)+5)-sx,sh=Math.min(img.height,Math.max(a.y,b.y,c.y)+5)-sy;ctx.drawImage(img,sx,sy,sw,sh,sx,sy,sw,sh);ctx.restore();}
 function perspective(source,fx){
  const w=source.width,h=source.height,out=makeCanvas(w,h),ctx=out.getContext('2d'),rx=fx.tiltX*Math.PI/180,ry=fx.tiltY*Math.PI/180,cosX=Math.cos(rx),sinX=Math.sin(rx),cosY=Math.cos(ry),sinY=Math.sin(ry),depth=Math.max(w,h)*fx.tiltDepth/100;
  function raw(x,y){x-=w/2;y-=h/2;const xx=x*cosY,z=-x*sinY,yy=y*cosX-z*sinX,zz=y*sinX+z*cosX,k=depth/(depth-zz);return{x:xx*k,y:yy*k};}
  const corners=[raw(0,0),raw(w,0),raw(w,h),raw(0,h)],minX=Math.min(...corners.map(p=>p.x)),maxX=Math.max(...corners.map(p=>p.x)),minY=Math.min(...corners.map(p=>p.y)),maxY=Math.max(...corners.map(p=>p.y)),scale=Math.min(w/(maxX-minX),h/(maxY-minY),1),cx=(minX+maxX)/2,cy=(minY+maxY)/2;
  function project(x,y){const p=raw(x,y);return{x:w/2+(p.x-cx)*scale,y:h/2+(p.y-cy)*scale};}
  // Approximate the projective transform with small clipped triangles.
  const n=18;for(let row=0;row<n;row++)for(let col=0;col<n;col++){const x0=w*col/n,y0=h*row/n,x1=w*(col+1)/n,y1=h*(row+1)/n,a={x:x0,y:y0},b={x:x1,y:y0},c={x:x1,y:y1},d={x:x0,y:y1},A=project(x0,y0),B=project(x1,y0),C=project(x1,y1),D=project(x0,y1);triangle(ctx,source,a,b,c,A,B,C);triangle(ctx,source,a,c,d,A,C,D);}
  return out;
 }
 function surface(image,w,h,pad,fx){if(image!==cachedBase){cachedBase=image;cachedSortKey='';cachedSorted=null;cachedSurfaceKey='';}const key=JSON.stringify([w,h,pad,fx]);if(key===cachedSurfaceKey&&cachedSurface)return cachedSurface;const c=makeCanvas(w+pad*2,h+pad*2),ctx=c.getContext('2d'),r=fx.corners?fx.radius:0;if(fx.shadow){ctx.save();ctx.shadowColor='rgba(0,0,0,.55)';ctx.shadowBlur=fx.shadowSize*2;ctx.shadowOffsetY=fx.shadowSize*.4;ctx.fillStyle='#000';rounded(ctx,pad,pad,w,h,r);ctx.fill();ctx.restore();}ctx.save();rounded(ctx,pad,pad,w,h,r);ctx.clip();ctx.drawImage(sortedBase(image,w,h,fx),pad,pad,w,h);ctx.restore();cachedSurface=fx.perspective&&(fx.tiltX||fx.tiltY)?perspective(c,fx):c;cachedSurfaceKey=key;return cachedSurface;}
 return{surface};
})();
