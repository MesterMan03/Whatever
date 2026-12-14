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
