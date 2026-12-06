const CustomGraphQLObjectType = require('./CustomGraphQLObjectType');

// `name` never reaches the constructor's `name:` — the guard must not fire.
function makeFixedType(model) {
  return new CustomGraphQLObjectType({name: 'Fixed', fields: {}});
}

module.exports = makeFixedType;
