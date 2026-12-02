import "./lib.js";

using TypeSpec.Reflection;

namespace Malakt;

extern dec writes(target: Operation);

extern dec confirm(target: Operation);

extern dec inAppOnly(target: Operation);

extern dec view(target: Operation);

extern dec session(target: Operation);

extern dec localFiles(target: Operation);

extern dec closed(target: Model);
