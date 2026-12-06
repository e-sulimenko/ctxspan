const mongoose = require('mongoose');

const Job = mongoose.model('Job', new mongoose.Schema({
  id: {type: String},
  status: {type: String},
}));

module.exports = Job;
