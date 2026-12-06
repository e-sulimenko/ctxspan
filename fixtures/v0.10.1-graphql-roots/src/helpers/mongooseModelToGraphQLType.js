const CustomGraphQLObjectType = require('./CustomGraphQLObjectType');

function capitalize(name) {
  return name.charAt(0).toUpperCase() + name.slice(1);
}

/**
 * The one-hop delegation the extractor must follow: `name` flows into
 * `mongooseSchemaToGraphQLType(name, …)`.
 */
function mongooseModelToGraphQLType(name, model, options = {}) {
  return mongooseSchemaToGraphQLType(name, model, model.schema, options);
}

function mongooseSchemaToGraphQLType(name, model, schema, options = {}) {
  return new CustomGraphQLObjectType({
    name: capitalize(name),
    fields: {},
  });
}

module.exports = mongooseModelToGraphQLType;
module.exports.mongooseSchemaToGraphQLType = mongooseSchemaToGraphQLType;
