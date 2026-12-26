/* eslint-disable @typescript-eslint/no-explicit-any */

export interface ExtendableConstructor<T = any> {
  new (...args: any[]): T;
  prototype: T & { __init__?: (...args: any[]) => void; super?: (...args: any[]) => any };
  extend<E extends Record<string, any>>(props: E): ExtendableConstructor<T & E>;
  isSubclass(cls: unknown): boolean;
  instantiate(args: any[]): T;
}

function createSubClass(
  Parent: any,
  props: Record<string, any>,
): ExtendableConstructor {
  function SubClass(this: any, ...args: any[]) {
    if (!(this instanceof SubClass)) {
      return new (SubClass as any)(...args);
    }
    const inst = this as any;
    if (typeof inst.__init__ === 'function') {
      inst.__init__(...args);
    }
  }

  SubClass.prototype = Object.create(Parent.prototype);
  SubClass.prototype.constructor = SubClass;
  SubClass.prototype.__super__ = Parent.prototype;

  for (const key of Object.keys(props)) {
    const desc = Object.getOwnPropertyDescriptor(props, key);
    if (desc) {
      Object.defineProperty(SubClass.prototype, key, desc);
      if (
        key !== 'prototype' &&
        key !== 'length' &&
        key !== 'name' &&
        key !== 'extend' &&
        key !== 'isSubclass' &&
        key !== 'instantiate'
      ) {
        Object.defineProperty(SubClass, key, desc);
      }
    }
  }

  (SubClass as any).extend = function (childProps: Record<string, any>) {
    return createSubClass(SubClass, childProps);
  };

  (SubClass as any).isSubclass = function (cls: unknown): boolean {
    if (typeof cls !== 'function') return false;
    return (
      cls === SubClass ||
      cls.prototype instanceof SubClass ||
      SubClass.prototype instanceof (cls as any)
    );
  };

  (SubClass as any).instantiate = function (args: any[]) {
    return new (SubClass as any)(...args);
  };

  return SubClass as unknown as ExtendableConstructor;
}

function BaseClassCtor(this: any, ...args: any[]) {
  if (typeof this.__init__ === 'function') {
    this.__init__(...args);
  }
}

BaseClassCtor.prototype.super = function (this: any, name: string, args?: any[]) {
  let proto = Object.getPrototypeOf(this);
  const currentFn = this[name];
  while (proto) {
    if (
      Object.prototype.hasOwnProperty.call(proto, name) &&
      proto[name] !== currentFn
    ) {
      if (typeof proto[name] === 'function') {
        return proto[name].apply(this, args || []);
      }
      return proto[name];
    }
    proto = Object.getPrototypeOf(proto);
  }
  return undefined;
};

BaseClassCtor.extend = function (props: Record<string, any>) {
  return createSubClass(BaseClassCtor, props);
};

BaseClassCtor.isSubclass = function (cls: unknown): boolean {
  return typeof cls === 'function' && cls.prototype instanceof BaseClassCtor;
};

BaseClassCtor.instantiate = function (args: any[]) {
  return new (BaseClassCtor as any)(...args);
};

export const baseclass = BaseClassCtor as unknown as ExtendableConstructor;

export const view = {
  extend<T extends Record<string, any>>(props: T): T & { __isView: true } {
    const base = {
      __isView: true as const,
      handleSave(this: any, _ev?: Event) {
        const maps = Array.from(document.querySelectorAll('.cbi-map'));
        return Promise.all(
          maps.map((m) => {
            const g = globalThis as any;
            return g.L?.dom?.callClassMethod?.(m, 'save') ?? Promise.resolve();
          }),
        );
      },
      handleReset(this: any, _ev?: Event) {
        const maps = Array.from(document.querySelectorAll('.cbi-map'));
        return Promise.all(
          maps.map((m) => {
            const g = globalThis as any;
            return g.L?.dom?.callClassMethod?.(m, 'reset') ?? Promise.resolve();
          }),
        );
      },
    };
    return Object.assign(base, props);
  },
};
