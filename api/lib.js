export const namespace = "Malakt";

const state = (name) => Symbol.for(`malakt-mahoz.${name}`);

const marks = {
  writes: state("writes"),
  confirm: state("confirm"),
  inAppOnly: state("inAppOnly"),
  view: state("view"),
  session: state("session"),
  localFiles: state("localFiles"),
  closed: state("closed"),
};

export function $writes(context, target) {
  context.program.stateSet(marks.writes).add(target);
}

export function $confirm(context, target) {
  context.program.stateSet(marks.confirm).add(target);
}

export function $inAppOnly(context, target) {
  context.program.stateSet(marks.inAppOnly).add(target);
}

export function $view(context, target) {
  context.program.stateSet(marks.view).add(target);
}

export function $session(context, target) {
  context.program.stateSet(marks.session).add(target);
}

export function $localFiles(context, target) {
  context.program.stateSet(marks.localFiles).add(target);
}

export function $closed(context, target) {
  context.program.stateSet(marks.closed).add(target);
}

export function has(program, mark, target) {
  return program.stateSet(marks[mark]).has(target);
}
