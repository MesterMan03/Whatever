import {expect, test} from "bun:test";
import {AnimationController} from "../../runtime/src/animation.ts";
import {PoseMath, Skeleton} from "../../runtime/src/pose.ts";

const rig=new Skeleton([{name:"a",position:[2,0,0]},{name:"b",parent:"a",position:[1,0,0]},{name:"tip",parent:"b",position:[1,0,0]}]);
test("two-link reach, pole, zero weight, limits, parallel and degenerate targets",()=>{
  const pose=rig.pose();
  expect(rig.twoBone(pose,"tip",{target:[3,0,0],pole:[2,1,0]}).reached).toBe(true);
  expect(rig.socket(pose,"b").position[1]).toBeGreaterThan(.8);
  expect(rig.twoBone(pose,"tip",{target:[3,0,0],pole:[2,-1,0]}).reached).toBe(true);
  expect(rig.socket(pose,"b").position[1]).toBeLessThan(-.8);
  const old=rig.pose(pose);
  rig.twoBone(pose,"tip",{target:[9,0,0],pole:[2,-1,0],weight:0});
  expect(pose).toEqual(old);
  expect(rig.twoBone(pose,"tip",{target:[9,0,0],pole:[2,0,0]}).residual).toBeCloseTo(5);
  expect(rig.twoBone(pose,"tip",{target:[2,0,0],pole:[2,0,0],bend:[0,90]}).residual).toBeCloseTo(Math.SQRT2);
  expect(rig.twoBone(pose,"tip",{target:[2,0,0],pole:[2,0,0]}).residual).toBeLessThan(.0001);
  expect(rig.twoBone(pose,"tip",{target:[1,0,0],pole:[2,0,0]}).reached).toBe(true);
  expect(()=>rig.twoBone(pose,"a",{target:[0,0,0],pole:[0,1,0]})).toThrow();
});
test("short path, markers across loops, seek, layers and independent playheads",()=>{
  const clips={motion:{duration:1,loop:true,markers:[{name:"half",time:.5}],tracks:{
    a:[{time:0,rotation:PoseMath.euler(0,170,0)},{time:1,rotation:PoseMath.euler(0,-170,0)}]}},
    offset:{duration:1,sample:(p:ReturnType<Skeleton["pose"]>)=>{p.b.position[0]=4;p.a.position[0]=9;}}};
  const c=new AnimationController(rig,clips).play("motion");
  const d=new AnimationController(rig,clips).play("motion");
  c.update(2.5);
  expect(c.markers.map(m=>m.loop)).toEqual([0,1,2]);
  expect(Math.abs(c.pose.a.rotation[1])).toBeCloseTo(1);
  expect(d.status()?.time).toBe(0);
  c.play("offset",{layer:"extra",mask:["b"],fade:1}).seek(.3).update(.5);
  expect(c.pose.a.position[0]).toBe(2);
  expect(c.pose.b.position[0]).toBe(2.5);
  c.stop("extra",.1).update(.3);
  expect(c.pose.b.position[0]).toBe(1);
  expect(c.markers).toHaveLength(0);
  expect(rig.rest.b.position[0]).toBe(1);
  expect(()=>c.update(-1)).toThrow();
});
test("single-layer results are independent of later samples, fades and rest",()=>{
  const controller = new AnimationController(rig,{
    idle:{duration:1,sample(p){p.b.position[0]=4;}},
    reach:{duration:1,sample(p){p.b.position[0]=8;}},
  }).play("idle");
  const p=controller.update(.01);
  p.b.position[0]=99;
  p.a.scale[1]=0;
  p.tip.rotation[3]=0;
  controller.play("reach",{fade:1});
  const mid=controller.update(.5);
  expect(mid.b.position[0]).toBeCloseTo(6);
  expect(mid.a.scale[1]).toBe(1);
  expect(mid.tip.rotation[3]).toBe(1);
  expect(p.b.position[0]).toBe(99);
  expect(controller.stop().update(0)).toEqual(rig.rest);
});
test("twoBone composes the changed chain under its original parent",()=>{
  const arm=new Skeleton([
    {name:"pivot",position:[2,1,-1],rotation:PoseMath.euler(0,90,0)},
    {name:"upper",position:[0,1,0],parent:"pivot"},
    {name:"lower",position:[1,0,0],parent:"upper"},
    {name:"tip",position:[1,0,0],parent:"lower"},
  ]);
  const p=arm.pose();
  const orientation=PoseMath.euler(10,30,50);
  const result=arm.twoBone(p,"tip",{target:[2,2,-2],pole:[3,2,-1],orientation});
  expect(result.reached).toBe(true);
  const socket=arm.socket(p,"tip");
  expect(result.position).toEqual(socket.position);
  expect(Math.abs(socket.rotation.reduce((s,n,i)=>s+n*orientation[i],0))).toBeCloseTo(1);
  expect(p.pivot).toEqual(arm.rest.pivot);
});
