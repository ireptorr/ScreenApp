use crate::capture::Image;
use std::fmt::Write as _;
fn gray(i:&Image)->Image{let mut o=i.clone();for p in o.px.chunks_exact_mut(4){let l=((p[0] as u32*29+p[1] as u32*150+p[2] as u32*77)>>8) as u8;p[0]=l;p[1]=l;p[2]=l;}o}
fn dark(i:&Image)->bool{let mut h=[0u32;256];for p in i.px.chunks_exact(4){h[p[1] as usize]+=1;}h.iter().enumerate().max_by_key(|x|x.1).unwrap().0<128}
fn inv(i:&Image)->Image{let mut o=i.clone();if dark(i){for p in o.px.chunks_exact_mut(4){for k in 0..3{p[k]=255-p[k];}}}o}
fn stretch(i:&Image)->Image{let mut o=i.clone();let lo=i.px.chunks_exact(4).map(|p|p[1]).min().unwrap() as i32;let hi=i.px.chunks_exact(4).map(|p|p[1]).max().unwrap() as i32;for p in o.px.chunks_exact_mut(4){let v=((p[1] as i32-lo)*255/(hi-lo).max(1)) as u8;p[0]=v;p[1]=v;p[2]=v;}o}
pub fn cubic(i:&Image,s:i32)->Image{let(w,h)=(i.w*s,i.h*s);let k=|t:f32|{let t=t.abs();if t<1.0{1.5*t*t*t-2.5*t*t+1.0}else if t<2.0{-0.5*t*t*t+2.5*t*t-4.0*t+2.0}else{0.0}};
 let mut mid=vec![0f32;(w*i.h*3) as usize];
 for y in 0..i.h{for x in 0..w{let fx=(x as f32+0.5)/s as f32-0.5;let b=fx.floor() as i32;for c in 0..3{let mut v=0.0;for d in -1..=2{let q=(b+d).clamp(0,i.w-1);v+=k(fx-(b+d) as f32)*i.px[((y*i.w+q)*4+c) as usize] as f32;}mid[((y*w+x)*3+c) as usize]=v;}}}
 let mut px=vec![255u8;(w*h*4) as usize];
 for y in 0..h{let fy=(y as f32+0.5)/s as f32-0.5;let b=fy.floor() as i32;for x in 0..w{for c in 0..3{let mut v=0.0;for d in -1..=2{let q=(b+d).clamp(0,i.h-1);v+=k(fy-(b+d) as f32)*mid[((q*w+x)*3+c) as usize];}px[((y*w+x)*4+c) as usize]=v.clamp(0.0,255.0) as u8;}}}
 Image{x:0,y:0,w,h,px}}
fn dup(i:&Image)->Image{let(w,h)=(i.w*2,i.h*2);let mut px=vec![0;(w*h*4) as usize];for y in 0..h{for x in 0..w{let a=((y/2*i.w+x/2)*4) as usize;let b=((y*w+x)*4) as usize;px[b..b+4].copy_from_slice(&i.px[a..a+4]);}}Image{x:0,y:0,w,h,px}}
pub fn nounder(i:&Image)->Image{let mut o=i.clone();let at=|x:i32,y:i32|i.px[((y*i.w+x)*4+1) as usize] as i32;
 for y in 2..i.h-2{let mut s=0;for x in 0..=i.w{let hit=x<i.w&&{let(a,m,b)=(at(x,y-2),at(x,y),at(x,y+2));(m-a).abs()>40&&(m-b).abs()>40&&(a-b).abs()<25};
  if !hit{if x-s>=12{for q in s..x{for d in -1..=1{let f=((y-2)*i.w+q) as usize*4;let t=((y+d)*i.w+q) as usize*4;let v=[i.px[f],i.px[f+1],i.px[f+2]];o.px[t..t+3].copy_from_slice(&v);}}}s=x+1;}}}o}
const T:&str="Fake Name Generator generates random and fictional identities (names, addresses, phone numbers, birthdays and more) in many languages and countries, for testing software, filling in sample data and writing. It's free and needs no account. Signing in with Google, GitHub or Microsoft lets you save identities, place bulk orders and use the API. Privacy policy.";
pub fn run(dir:&str){let mut r=String::new();
 let body=T.replace("free","<b>free</b>").replace("needs no account","<b>needs no account</b>").replace("Google, GitHub","<b>Google, GitHub</b>").replace("Privacy policy","<a>Privacy policy</a>");
 for (name,bg,fg) in [("dark","#17181c","#e8e8ea"),("light","#fff","#333")]{
 let mut h=format!("<!doctype html><meta charset=utf-8><style>body{{margin:0;background:{bg};color:{fg};overflow:hidden;font-family:Segoe UI}}div{{position:absolute;left:0;width:760px;padding:12px 20px;box-sizing:border-box;line-height:1.5}}a{{text-decoration:underline}}</style>");
 for (n,s) in [13,14,15,16].iter().enumerate(){let _=write!(h,"<div style='top:{}px;font-size:{s}px'>{body}</div>",n*180);}
 let f=std::path::Path::new(dir).join(format!("{name}.html"));let _=std::fs::write(&f,h);
 let mut c=std::process::Command::new(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe").args(["--no-first-run","--kiosk","--edge-kiosk-type=fullscreen",&format!("--user-data-dir={}",std::env::temp_dir().join("lab").join(name).display()),&format!("file:///{}",f.display().to_string().replace('\\',"/"))]).spawn().unwrap();
 std::thread::sleep(std::time::Duration::from_secs(12));
 let full=crate::capture::grab_virtual_screen(false,false).unwrap();let _=c.kill();
 let _=std::fs::write(std::path::Path::new(dir).join(format!("lab-{name}.png")),crate::output::encode_png(&full).unwrap());
 for n in 0..4{let im=full.crop(0,n*180,780,170);
  let g=gray(&im);let u=nounder(&im);let gi=inv(&g);let gu=inv(&gray(&u));
  let v:Vec<(&str,Image)>=vec![("dup2",dup(&im)),("1x",im.clone()),("cub2",cubic(&im,2)),("cub3",cubic(&im,3)),("gi2",cubic(&gi,2)),("gi3",cubic(&gi,3)),("u2",cubic(&u,2)),("u3",cubic(&u,3)),("ugi2",cubic(&gu,2)),("ugi3",cubic(&gu,3)),("ugis2",cubic(&stretch(&gu),2)),("ugis3",cubic(&stretch(&gu),3))];
  for (k,i) in v{let t0=std::time::Instant::now();let ls=std::thread::spawn(move||crate::ocr::with_com(||crate::ocr::lab(&i))).join().unwrap().unwrap_or_default();
   let got:Vec<&str>=ls.iter().flat_map(|l|l.split_whitespace()).collect();let want:Vec<&str>=T.split_whitespace().collect();
   let miss:Vec<&&str>=want.iter().filter(|w|!got.contains(w)).collect();
   let _=writeln!(r,"LAB {name} {}px {k:6} {:3}ms manque {:?}  LIGNES {:?}",13+n,t0.elapsed().as_millis(),miss,ls);}
 }}
 let _=std::fs::write(std::path::Path::new(dir).join("lab.txt"),r);}
