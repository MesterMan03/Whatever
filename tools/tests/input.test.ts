import { expect, test } from "bun:test";
import {
  Display,
  Platform,
  Input,
  PressedKeys,
  _updateInput,
  _updateViewport,
  type KeyCode,
} from "../../runtime/src/input.ts";
import { GestureTracker } from "../../runtime/src/gestures.ts";
import { Time, _updateTime } from "../../runtime/src/time.ts";

test("touch snapshots and viewport metadata are immutable and reset without a client", () => {
  const point = {
    id: 8,
    phase: "began" as const,
    position: [3, 4] as [number, number],
    delta: [0, 0] as [number, number],
    pressure: 0.5,
    pen: true,
  };
  _updateInput([], [0, 0], false, [], [], undefined, [], undefined, true, false, [point], {
    width: 360,
    pixelRatio: 3,
    refreshRate: null,
    insets: [8, 2, 16, 2],
    os: "ios",
    web: true,
    touch: true,
    mouse: false,
    keyboard: false,
    gamepad: true,
    microphone: false,
    haptics: false,
  });
  const held = Input.touches;
  point.position[0] = 123;
  expect(held[0].position).toEqual([3, 4]);
  for (const value of [
    held,
    held[0],
    held[0].position,
    held[0].delta,
    Display.safeArea,
    Platform.capabilities,
  ])
    expect(Object.isFrozen(value)).toBe(true);
  expect([Platform.runtime, Platform.os, Platform.capabilities.touch]).toEqual([
    "web",
    "ios",
    true,
  ]);
  expect([
    Display.width,
    Display.height,
    Display.orientation,
    Display.pixelRatio,
    Display.refreshRate,
  ]).toEqual([360, 720, "portrait", 3, null]);
  expect(Display.safeArea.bottom).toBe(16);
  _updateInput([], [0, 0], false);
  expect(Input.touches).toHaveLength(0);
  expect(Platform.capabilities.touch).toBe(true);
  _updateViewport();
  expect(Platform.capabilities.touch).toBe(false);
  expect(Display.safeArea.bottom).toBe(0);
  expect(held[0].id).toBe(8);
});

test("gesture trackers isolate contacts, cancel taps and combine pinch and rotation", () => {
  const gestures = new GestureTracker();
  const point = (
    id: number,
    phase: import("../../runtime/src/input.ts").TouchPoint["phase"],
    x = 0,
    y = 0,
  ) => ({ id, phase, position: [x, y], delta: [x, y], pen: false, pressure: 0.5 }) as const;
  const tap = [point(1, "began"), point(1, "ended")];
  gestures.update([], 20);
  expect(gestures.update(tap, 0)[0].kind).toBe("tap");
  expect(gestures.update(tap, 0.4)[0].kind).toBe("tap");
  expect(gestures.update(tap, 0.2)[0].kind).toBe("doubleTap");
  gestures.update([point(1, "began")], 0);
  expect(gestures.update([point(1, "stationary")], 0.5)[0].kind).toBe("longPress");
  expect(gestures.update([point(1, "ended")], 0.1)).toEqual([]);
  gestures.update([point(1, "began"), point(2, "began", 20)], 0);
  const transform = gestures.update([point(1, "stationary"), point(2, "moved", 0, 40)], 0.01);
  expect(transform).toMatchObject([
    { kind: "transform", scale: 2, rotation: Math.PI / 2, center: [0, 20] },
  ]);
  expect(gestures.update([point(1, "ended"), point(2, "cancelled")], 0.01)).toEqual([]);
  gestures.update([point(4, "began")], 0);
  expect(gestures.update([point(4, "moved", 90)], 0.1)[0].kind).toBe("drag");
  expect(gestures.update([point(4, "ended", 100)], 0.1).at(-1)?.kind).toBe("swipe");
});

test("held keys support typed queries, alternatives, chords and existing includes checks", () => {
  const keys = new PressedKeys(["KeyW", "ShiftRight", "NumpadEnter"]);
  expect(keys.isPressed("KeyW")).toBe(true);
  expect(keys.includes("KeyW")).toBe(true);
  expect(keys.isPressed("KeyS")).toBe(false);
  expect(keys.includes("Enter")).toBe(false);
  expect(keys.isAnyPressed("ArrowUp", "KeyW")).toBe(true);
  expect(keys.isAnyPressed("ArrowDown", "KeyS")).toBe(false);
  expect(keys.areAllPressed("KeyW", "ShiftRight")).toBe(true);
  expect(keys.areAllPressed("KeyW", "ShiftLeft")).toBe(false);
  expect(keys.isAnyPressed()).toBe(false);
  expect(keys.areAllPressed()).toBe(true);
});

test.each([
  ["ShiftLeft", "ShiftRight", "isShiftPressed"],
  ["ControlLeft", "ControlRight", "isControlPressed"],
  ["AltLeft", "AltRight", "isAltPressed"],
  ["SuperLeft", "SuperRight", "isSuperPressed"],
] as const)("%s and %s both satisfy %s", (left, right, method) => {
  expect(new PressedKeys([left])[method]()).toBe(true);
  expect(new PressedKeys([right])[method]()).toBe(true);
  expect(new PressedKeys([left, right])[method]()).toBe(true);
  expect(new PressedKeys(["KeyW"])[method]()).toBe(false);
});

test("snapshots own immutable, iterable and serializable key data", () => {
  const source: KeyCode[] = ["KeyW", "ShiftRight", "KeyW"];
  const keys = new PressedKeys(source);
  source.splice(0, source.length, "KeyS");
  expect(keys.size).toBe(2);
  expect([...keys]).toEqual(["KeyW", "ShiftRight"]);
  expect(JSON.stringify(keys)).toBe('["KeyW","ShiftRight"]');
  expect(Object.isFrozen(keys)).toBe(true);
  expect(() => (keys.toArray() as KeyCode[]).push("KeyS")).toThrow(TypeError);
  const copy = [...keys];
  copy.push("KeyS");
  expect(keys.isPressed("KeyS")).toBe(false);
  expect(keys.isPressed("KeyW")).toBe(true);
});

test("empty snapshots expose no held keys or modifiers", () => {
  const keys = new PressedKeys();
  expect(keys.size).toBe(0);
  expect([...keys]).toEqual([]);
  expect(keys.isPressed("Space")).toBe(false);
  expect(keys.isShiftPressed()).toBe(false);
  expect(keys.isControlPressed()).toBe(false);
  expect(keys.isAltPressed()).toBe(false);
  expect(keys.isSuperPressed()).toBe(false);
});

test("shared input and timing expose read-only current-tick values and retain old snapshots", () => {
  expect(Time.tickNumber).toBe(0);
  expect(Time.deltaSeconds).toBe(0);
  expect(Input.keysPressed.size).toBe(0);
  expect(Input.mouseDelta).toEqual([0, 0]);
  expect(Input.mouseCaptured).toBe(false);

  const motion: [number, number] = [3, -2];
  _updateTime(42, 0.02);
  _updateInput(["KeyW", "ShiftRight", "ControlLeft", "AltRight", "SuperLeft"], motion, true);
  expect(Time.tickNumber).toBe(42);
  expect(Time.deltaSeconds).toBe(0.02);
  expect(Input.isPressed("KeyW")).toBe(true);
  expect(Input.isAnyPressed("ArrowUp", "KeyW")).toBe(true);
  expect(Input.areAllPressed("KeyW", "ShiftRight")).toBe(true);
  expect(Input.isShiftPressed()).toBe(true);
  expect(Input.isControlPressed()).toBe(true);
  expect(Input.isAltPressed()).toBe(true);
  expect(Input.isSuperPressed()).toBe(true);
  expect(Input.mouseCaptured).toBe(true);
  const previousKeys = Input.keysPressed;
  const previousMouse = Input.mouseDelta;
  motion[0] = 999;
  expect(Input.mouseDelta).toEqual([3, -2]);
  expect(Reflect.set(Input, "mouseCaptured", false)).toBe(false);
  expect(Reflect.set(Input, "keysPressed", new PressedKeys())).toBe(false);
  expect(Reflect.set(Input, "isPressed", () => false)).toBe(false);
  expect(Reflect.set(Time, "deltaSeconds", 999)).toBe(false);
  expect(Reflect.set(Time, "tickNumber", 999)).toBe(false);
  expect(Reflect.set(Input.mouseDelta, "0", 999)).toBe(false);

  _updateTime(43, 0.04);
  _updateInput(["KeyS"], [99, 88], false);
  expect(Time.tickNumber).toBe(43);
  expect(Time.deltaSeconds).toBe(0.04);
  expect(Input.isPressed("KeyS")).toBe(true);
  expect(Input.isPressed("KeyW")).toBe(false);
  expect(Input.isShiftPressed()).toBe(false);
  expect(Input.mouseCaptured).toBe(false);
  expect(Input.mouseDelta).toEqual([0, 0]);
  expect(previousKeys.isPressed("KeyW")).toBe(true);
  expect(previousKeys.isPressed("KeyS")).toBe(false);
  expect(previousMouse).toEqual([3, -2]);

  _updateTime(44, 0.01);
  _updateInput([], [1, 2], true);
  expect(Input.keysPressed.size).toBe(0);
  expect(Input.mouseDelta).toEqual([1, 2]);
});


test("mouse snapshots preserve quick clicks and clear when capture is lost", () => {
  _updateInput([], [0, 0], true, [], ["Left"]);
  expect(Input.isMouseButtonDown("Left")).toBe(false);
  expect(Input.wasMouseButtonPressed("Left")).toBe(true);
  const edges = Input.mouseButtonsPressed;
  expect(Object.isFrozen(edges)).toBe(true);
  _updateInput([], [0, 0], true, ["Left"], []);
  expect(Input.isMouseButtonDown("Left")).toBe(true);
  expect(Input.wasMouseButtonPressed("Left")).toBe(false);
  expect(edges).toEqual(["Left"]);
  _updateInput([], [0, 0], false, ["Left"], ["Right"]);
  expect(Input.mouseButtons).toEqual([]);
  expect(Input.mouseButtonsPressed).toEqual([]);
});

test("controllers, hotplug and actions share immutable per-tick snapshots",()=>{
  const move=Input.vector2(Input.stick("left",{deadzone:0.2}),Input.keys2D({up:"KeyW",down:"KeyS",left:"KeyA",right:"KeyD"}));
  const controls=Input.defineActions({move,jump:Input.button(Input.key("Space"),Input.padButton("south")),brake:Input.axis(Input.trigger("left"))});
  const second=Input.defineActions({jump:Input.button(Input.padButton("south"))},{gamepadId:"other"});
  const frame:import("../../runtime/src/controllers.ts").ControllerFrame={pads:{"0":{id:"one",xbox:true,down:[],pressed:["south"],released:["south"],leftStick:[0.6,0],rightStick:[0,0],leftTrigger:0.3,rightTrigger:0}},keysDown:[],keysUp:[],connected:["one"],disconnected:[]};
  _updateInput([], [0,0],false,[],[],frame);
  const old=Input.gamepads[0];
  expect(controls.move.value[0]).toBeCloseTo(0.5);
  expect(controls.brake.value).toBeCloseTo(0.3);
  expect(controls.jump.wasPressed).toBe(true);
  expect(controls.jump.wasReleased).toBe(true);
  expect(controls.jump.value).toBe(false);
  expect(controls.jump.prompt()?.label).toBe("A");
  expect(second.jump.wasPressed).toBe(false);
  expect(Input.connectedGamepads).toEqual(["one"]);
  expect(Object.isFrozen(old.leftStick)).toBe(true);
  _updateInput(["KeyD","KeyW"],[0,0],false,[],[],{pads:{},keysDown:["Space"],keysUp:["Space"],connected:[],disconnected:["one"]});
  expect(Input.disconnectedGamepads).toEqual(["one"]);
  expect(Input.wasKeyReleased("Space")).toBe(true);
  expect(controls.jump.wasPressed).toBe(true);
  expect(controls.jump.prompt()?.label).toBe("Space");
  expect(Math.hypot(...controls.move.value)).toBeCloseTo(1);
  controls.jump.rebind(Input.key("KeyD"));
  expect(controls.jump.value).toBe(true);
  expect(controls.jump.wasPressed).toBe(false);
  expect(old.wasPressed("south")).toBe(true);
  _updateInput([], [0,0],false);
});

test("mouse and threshold binding edges remain distinct from aggregate transitions",()=>{
 const {jump}=Input.defineActions({jump:Input.button(Input.key("KeyA"),Input.mouseButton("Left"),Input.triggerButton("right"))});
 _updateInput([], [0,0],true);
 _updateInput(["KeyA"], [0,0],true);
 expect(Input.isKeyDown("KeyA")).toBe(true);
 expect(jump.becameDown).toBe(true);
 _updateInput(["KeyA"],[0,0],true,["Left"],["Left"]);
 expect(jump.wasPressed).toBe(true);
 expect(jump.becameDown).toBe(false);
 _updateInput(["KeyA"],[0,0],true,[],[],undefined,["Left"]);
 expect(jump.wasReleased).toBe(true);
 expect(jump.becameUp).toBe(false);
 _updateInput([],[0,0],true);
 expect(jump.becameUp).toBe(true);
 _updateInput([],[0,0],true,[],["Left"],undefined,["Left"]);
 expect([jump.wasPressed,jump.wasReleased,jump.value]).toEqual([true,true,false]);
 const pad={id:"p",down:[],pressed:[],released:[],leftStick:[0,0] as const,rightStick:[0,0] as const,leftTrigger:0,rightTrigger:0.6};
 _updateInput([],[0,0],false,[],[],{pads:{p:pad},keysDown:[],keysUp:[],connected:[],disconnected:[]});
 expect(jump.wasPressed).toBe(true);
 _updateInput([],[0,0],false);
 expect(jump.wasReleased).toBe(true);
 expect(()=>Input.triggerButton("left",0)).toThrow();
});
