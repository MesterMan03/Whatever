import type { Entity } from "./components/ecs.ts";
import type { EntityReference } from "./references.ts";

export type PhysicsVec3 = [number, number, number];
/** Quaternion in xyzw order. */
export type PhysicsQuat = [number, number, number, number];
export type PhysicsEntityInput = EntityReference | string;
export type PhysicsBodyType = "dynamic" | "fixed" | "kinematicPosition" | "kinematicVelocity";
export type PhysicsLockedAxis =
  | "translationX"
  | "translationY"
  | "translationZ"
  | "rotationX"
  | "rotationY"
  | "rotationZ";
export type PhysicsJointAxis =
  | "linearX"
  | "linearY"
  | "linearZ"
  | "angularX"
  | "angularY"
  | "angularZ";
export type PhysicsCombineRule = "Average" | "Min" | "Multiply" | "Max";
export type PhysicsMotorModel = "AccelerationBased" | "ForceBased";
export interface PhysicsSpringCoefficients {
  naturalFrequency: number;
  dampingRatio: number;
}
export interface PhysicsMassProperties {
  mass: number;
  centerOfMass: PhysicsVec3;
  principalAngularInertia: PhysicsVec3;
  principalInertiaLocalFrame?: PhysicsQuat;
}
export interface PhysicsGroups {
  memberships?: number;
  filter?: number;
  testMode?: "And" | "Or";
}
/** Native Rapier 0.36.1 integration knobs. dt belongs to the engine tick clock. */
export interface PhysicsIntegrationOptions {
  minCcdDt?: number;
  contactSoftness?: Partial<PhysicsSpringCoefficients>;
  staticContactSoftness?: Partial<PhysicsSpringCoefficients>;
  warmstartCoefficient?: number;
  lengthUnit?: number;
  normalizedAllowedLinearError?: number;
  normalizedMaxCorrectiveVelocity?: number;
  normalizedPredictionDistance?: number;
  normalizedMaxLinearVelocity?: number;
  numSolverIterations?: number;
  numInternalPgsIterations?: number;
  numInternalStabilizationIterations?: number;
  maxCcdSubsteps?: number;
  contactClustering?: boolean;
  contactRecycling?: boolean;
  normalizedContactRecycleDistance?: number;
  frictionInBiasPass?: boolean;
  warmstartJoints?: boolean;
  frictionModel?: "Simplified" | "Coulomb";
  /** Native tuning retained for backend completeness; soft-body ECS components are not exposed yet. */
  softBodies?: {
    resweepStrain?: number;
    maxExtraSubsteps?: number;
    contactStiffening?: number;
    recovery?: {
      authoredVelocityMargin?: boolean;
      edgeSpeculation?: boolean;
      invertedCellDetection?: boolean;
      selfCrossingDetection?: boolean;
      detectionMotionGating?: boolean;
      crossBodyDetection?: boolean;
      selfStandDown?: boolean;
      crossBodyExpelGate?: boolean;
      edgeStandDown?: boolean;
      crossingRepulsion?: boolean;
      crossingRepulsionGuide?: boolean;
      crossingRepulsionSelfGuide?: boolean;
      recoveryPace?: number;
      overlapConstraints?: boolean;
      overlapRigid?: boolean;
      overlapSkipSelfTangled?: boolean;
      overlapEdgeStandDown?: boolean;
      overlapConstraintPace?: number;
      overlapPatchConstraints?: "Keep" | "StandDown" | "AlongNormal";
      overlapSkinVolume?: boolean;
      overlapKeptDepth?: number;
      overlapSelfRegions?: boolean;
      overlapNormalPush?: boolean;
      overlapMultiVolume?: boolean;
      overlapSplit?: number;
      overlapPatience?: number;
      overlapProgressMargin?: number;
    };
  };
}
export interface PhysicsWorldOptions {
  dimension?: "3d";
  gravity?: PhysicsVec3;
  substeps?: number;
  timeScale?: number;
  rapier?: { integration?: PhysicsIntegrationOptions };
}
export interface PhysicsBodyRapierOptions {
  additionalSolverIterations?: number;
  additionalPgsIterations?: number;
  dominanceGroup?: number;
  softCcdPrediction?: number;
  allowFastRotation?: boolean;
  gyroscopicForcesEnabled?: boolean;
  additionalMass?: number;
  additionalMassProperties?: PhysicsMassProperties | null;
  activation?: {
    normalizedLinearThreshold?: number;
    angularThreshold?: number;
    timeUntilSleep?: number;
  };
  /** A decimal u128 string, preserving all 128 bits across IPC. */
  userData?: string;
}
export interface PhysicsBodyOptions {
  world?: PhysicsEntityInput;
  gravityScale?: number;
  linearDamping?: number;
  angularDamping?: number;
  ccd?: boolean;
  canSleep?: boolean;
  enabled?: boolean;
  lockedAxes?: PhysicsLockedAxis[];
  rapier?: PhysicsBodyRapierOptions;
}
/** All dimensions are full sizes. A capsule's height includes its two hemispherical caps. */
export type PhysicsShapeData =
  | { type: "sphere"; radius: number }
  | { type: "box"; size: PhysicsVec3; borderRadius?: number }
  | { type: "capsule"; radius: number; height: number }
  | { type: "cylinder"; radius: number; height: number }
  | { type: "cone"; radius: number; height: number }
  | { type: "plane"; normal: PhysicsVec3 }
  | { type: "convexHull"; points: PhysicsVec3[] }
  | {
      type: "triMesh";
      vertices: PhysicsVec3[];
      indices: [number, number, number][];
      flags?: number;
    }
  | {
      type: "compound";
      parts: { position?: PhysicsVec3; rotation?: PhysicsQuat; shape: PhysicsShapeData }[];
    };
export interface PhysicsColliderRapierOptions {
  frictionCombineRule?: PhysicsCombineRule;
  restitutionCombineRule?: PhysicsCombineRule;
  collisionGroups?: PhysicsGroups;
  solverGroups?: PhysicsGroups;
  /** Native ActiveCollisionTypes bitmask. */
  activeCollisionTypes?: number;
  contactSkin?: number;
  contactForceEventThreshold?: number;
  massProperties?: PhysicsMassProperties | null;
  userData?: string;
}
export interface PhysicsColliderOptions {
  /** Omitted: same entity. null: standalone fixed collider. Otherwise: explicit body entity. */
  body?: PhysicsEntityInput | null;
  /** Standalone colliders select a world; attached colliders inherit their body's world. */
  world?: PhysicsEntityInput;
  shape: PhysicsShapeData;
  /** Local offset from the body, or from the entity's world pose for standalone colliders. */
  position?: PhysicsVec3;
  rotation?: PhysicsQuat;
  mass?: number | null;
  density?: number | null;
  friction?: number;
  restitution?: number;
  sensor?: boolean;
  enabled?: boolean;
  events?: ("collision" | "contactForce")[];
  rapier?: PhysicsColliderRapierOptions;
}
export interface PhysicsLimits {
  min: number;
  max: number;
}
export interface PhysicsMotor {
  targetPosition?: number;
  targetVelocity?: number;
  stiffness?: number;
  damping?: number;
  maxForce?: number;
  model?: PhysicsMotorModel;
}
export interface PhysicsJointRapierOptions {
  /** Override the factory's locked degrees of freedom (particularly useful for generic joints). */
  lockedAxes?: PhysicsJointAxis[] | null;
  coupledAxes?: PhysicsJointAxis[];
  limits?: Partial<Record<PhysicsJointAxis, PhysicsLimits>>;
  motors?: Partial<Record<PhysicsJointAxis, PhysicsMotor>>;
  softness?: PhysicsSpringCoefficients;
  userData?: string;
}
export type PhysicsJointType = "fixed" | "revolute" | "prismatic" | "spherical" | "generic";
export type PhysicsJointOptions = (
  | { connectedBody: PhysicsEntityInput }
  | { /** @deprecated Use connectedBody */ bodyB: PhysicsEntityInput; connectedBody?: undefined }
) & {
  /** @deprecated Put the joint on body A and use connectedBody. */
  bodyA?: PhysicsEntityInput;
  /** @deprecated Use connectedBody. */
  bodyB?: PhysicsEntityInput;
  solver?: "impulse" | "multibody";
  /** Anchors, orientations and axes are in each body's local frame. */
  anchorA?: PhysicsVec3;
  anchorB?: PhysicsVec3;
  rotationA?: PhysicsQuat;
  rotationB?: PhysicsQuat;
  axisA?: PhysicsVec3 | null;
  axisB?: PhysicsVec3 | null;
  contactsEnabled?: boolean;
  enabled?: boolean;
  /** Friendly single-axis limits/motor for revolute and prismatic joints. */
  limits?: PhysicsLimits | null;
  motor?: PhysicsMotor | null;
  rapier?: PhysicsJointRapierOptions;
};
export interface PhysicsBodyState {
  readonly world: Entity;
  readonly position: PhysicsVec3;
  readonly rotation: PhysicsQuat;
  readonly linearVelocity: PhysicsVec3;
  readonly angularVelocity: PhysicsVec3;
  readonly sleeping: boolean;
  readonly mass: number;
  readonly centerOfMass: PhysicsVec3;
  /** This world's last completed solver tick; earlier commands may already be reflected in state. */
  readonly tickNumber: number;
}
export type PhysicsStatusData = Readonly<
  Partial<
    Record<
      "world" | "body" | "collider" | "joint",
      { readonly active: boolean; readonly error: string | null }
    >
  >
>;
export interface PhysicsQueryFilter {
  groups?: PhysicsGroups;
  /** Native QueryFilterFlags bitmask. */
  flags?: number;
  excludeBody?: PhysicsEntityInput;
  excludeCollider?: PhysicsEntityInput;
}
export interface PhysicsRayOptions extends PhysicsQueryFilter {
  maxDistance: number;
  solid?: boolean;
}
export interface PhysicsShapeQueryOptions extends PhysicsQueryFilter {
  rotation?: PhysicsQuat;
}
export interface PhysicsCastOptions extends PhysicsShapeQueryOptions {
  targetDistance?: number;
  stopAtPenetration?: boolean;
}
export interface PhysicsCastHit extends PhysicsRayHit {
  fraction: number;
}
export interface PhysicsCharacterOptions extends PhysicsShapeQueryOptions {
  up?: PhysicsVec3;
  offset?: number;
  slide?: boolean;
  maxSlopeClimbAngle?: number;
  minSlopeSlideAngle?: number;
  snapToGround?: number;
  autostep?: { maxHeight: number; minWidth: number; includeDynamicBodies?: boolean };
}
export interface PhysicsCharacterMovement {
  translation: PhysicsVec3;
  grounded: boolean;
  sliding: boolean;
  normals: PhysicsVec3[];
}
export interface PhysicsShapeHit {
  collider: Entity;
  body: Entity | null;
}
export interface PhysicsRayHit extends PhysicsShapeHit {
  distance: number;
  point: PhysicsVec3;
  normal: PhysicsVec3;
}
export type PhysicsEventData = {
  world: Entity;
  colliderA: Entity;
  colliderB: Entity;
  tickNumber: number;
  substep: number;
  phase: "step";
} & (
  | { kind: "started" | "stopped"; sensor: boolean; removed: boolean }
  | {
      kind: "contactForce";
      totalForce: PhysicsVec3;
      totalForceMagnitude: number;
      maxForceDirection: PhysicsVec3;
      maxForceMagnitude: number;
    }
);
