const mongooseSchemaToGraphQLType = require('../../helpers/mongooseModelToGraphQLType');

const Type = mongooseSchemaToGraphQLType('Order', Order, {});

module.exports = Type;
